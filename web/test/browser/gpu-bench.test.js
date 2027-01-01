// The Performance page's Benchmark tab (pages/gpu-bench.js) in the whole website, fed
// with made-up answers (gpu-bench-service.js): Candela's own started, followed and
// stopped; a program that waits for its user, recorded and finished; what isn't on the
// PC behind "More" with its maker's page; results of one benchmark at a time with their
// differences, another reference, every value, a name and Delete; what the tab says
// when it can't measure; at 390 and 1440 px, every control named.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, start, unnamedControls, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';
import { CARDS } from './gpu-cards.js';
import { bench, program, programs, readings, results, running } from './gpu-bench-service.js';

const skip = await skipReason();
const ID = 'astral8';

/** The service with the benchmark, and what the page sent. @param {any} [over] what its answer has instead @param {Record<string, unknown>} [more] */
function service(over = {}, more = {}) {
  const state = /** @type {any} */ ({ answer: bench(ID, over) });
  /** @type {{ method: string, path: string, body: unknown }[]} */
  const sent = [];
  const note = (/** @type {any} */ c) => { sent.push({ method: c.method, path: c.path, body: c.body }); };
  const api = pretend({
    '/api/status': { version: '0.2.0', optional_modules: ['gpu_stability'] },
    '/api/gpu': { gpus: [CARDS.astral8], presets: {}, profile_presets: {}, apply_at_start: false, trials: {} },
    '/api/gpu-tune': { cards: [], live: null },
    '/api/gpu-bench': () => state.answer,
    '/api/gpu-test/samples': readings,
    'POST /api/gpu-bench/start': (/** @type {any} */ c) => {
      note(c);
      state.answer = { ...state.answer, running: c.body.program ? program(ID, 'waiting', c.body.program) : running(ID) };
      return { running: state.answer.running };
    },
    'POST /api/gpu-bench/stop': (/** @type {any} */ c) => { note(c); state.answer = { ...state.answer, running: null }; return { stopping: true }; },
    ...Object.fromEntries(results(ID).flatMap((r) => [
      [`PUT /api/gpu-bench/results/${r.id}`, (/** @type {any} */ c) => {
        note(c);
        state.answer = { ...state.answer, results: state.answer.results.map((/** @type {any} */ x) => (x.id === r.id ? { ...x, name: c.body.name } : x)) };
        return { result: r };
      }],
      [`DELETE /api/gpu-bench/results/${r.id}`, (/** @type {any} */ c) => {
        note(c);
        state.answer = { ...state.answer, results: state.answer.results.filter((/** @type {any} */ x) => x.id !== r.id) };
        return { deleted: true };
      }],
    ])),
    ...more,
  });
  return { api, state, sent };
}

/** Text with its spaces made one. @param {import('playwright-core').Locator} l */
const text = async (l) => (await l.innerText()).replace(/\s+/g, ' ').trim();

/** Opens the card's Benchmark tab. @param {import('playwright-core').Page} page @param {string} base */
async function openTab(page, base) {
  await liveService(page);
  await page.goto(`${base}/#/performance/${ID}/bench`);
  await shows(page, 'performance');
  const tab = page.locator('cd-gpu-bench');
  await tab.locator('.gpu-bench, cd-empty').first().waitFor({ timeout: 8000 });
  return tab;
}

/** The table's rows: their cells' texts, without the menu's. @param {import('playwright-core').Locator} tab */
const rows = (tab) => tab.locator('cd-table tbody tr').evaluateAll((list) => list.map((tr) => [...tr.children].slice(0, -1)
  .map((td) => /** @type {HTMLElement} */ (td).innerText.replace(/\s+/g, ' ').trim())));

describe('the Performance page’s Benchmark', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(() => h?.close());

  for (const width of [390, 1440]) {
    test(`results held against stock, at ${width} px`, async () => {
      const { api } = service();
      const { page, problems, context } = await h.page({ width, height: 900, api });
      const tab = await openTab(page, h.url);
      assert.equal(await text(page.locator('.gpu-tabs [aria-selected="true"]')), 'Benchmark');
      assert.equal(await page.title(), 'Benchmark – Performance – Candela');
      assert.deepEqual((await tab.locator('cd-table thead th').allInnerTexts()).map((x) => x.trim()), ['On the card', 'Score', 'Power', 'Per watt', 'GPU', 'VRAM', 'Date', '']);
      const list = await rows(tab);
      assert.deepEqual(list.map((r) => r.slice(0, 4)), [
        ['Efficient +180 MHz · 2820 MHz', '22,081 +1.1 %', '431 W −25 %', '51.2 +35 %'],
        ['Quiet evening 450 W · −50 mV', '20,754 −5.0 %', '398 W −31 %', '52.1 +37 %'],
        ['Before the undervolt Reference Stock', '21,840', '575 W', '38.0'],
        ['Set by hand Failed ? +345 MHz', '–', '–', '–'],
        ['Stock Stopped', '–', '571 W', '–'],
      ]);
      assert.deepEqual(list[0].slice(4, 6), ['59 °C', '67 °C']);
      // Less power is the better side, less score isn't: only what is better is coloured.
      assert.deepEqual(await tab.locator('cd-table tbody tr').nth(1).locator('.gpu-bench-d').evaluateAll((x) => x.map((e) => /** @type {HTMLElement} */ (e).dataset.is)), ['other', 'better', 'better']);
      // Why it failed is behind its "?".
      await tab.getByRole('button', { name: 'Why' }).click();
      assert.match(await text(page.locator('.tip .tip-body')), /^the card computed a wrong result/);
      await page.keyboard.press('Escape');
      // The menu is in reach although the values scroll; nothing else is wider than the window.
      const menu = await tab.getByRole('button', { name: 'More for Efficient' }).boundingBox();
      assert.ok(menu && menu.x + menu.width <= width, 'the menu is outside');
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), 'the page is wider than its window');
      assert.deepEqual(await unnamedControls(page), []);
      assert.deepEqual(real(problems), []);
      await context.close();
    });
  }

  test('another benchmark’s results, another reference, none', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    const tab = await openTab(page, h.url);
    await tab.getByRole('button', { name: 'More for Quiet evening' }).click();
    await page.getByRole('menuitem', { name: 'Compare with this' }).click();
    await until(page, () => document.querySelector('cd-gpu-bench [data-role="reference"]')?.closest('tr')?.textContent?.includes('Quiet evening'));
    assert.deepEqual((await rows(tab)).map((r) => r[1]), ['22,081 +6.4 %', '20,754', '21,840 +5.2 %', '–', '–']);
    await tab.getByLabel('Compare with').selectOption('none');
    await until(page, () => !document.querySelector('cd-gpu-bench .gpu-bench-d'));
    // A program's: frames instead of a score, held against its own stock result.
    await tab.getByRole('combobox', { name: 'Benchmark' }).selectOption({ label: 'FurMark 2' });
    await until(page, () => document.querySelectorAll('cd-gpu-bench cd-table tbody tr').length === 2);
    assert.deepEqual((await tab.locator('cd-table thead th').allInnerTexts()).slice(0, 5).map((x) => x.trim()), ['On the card', 'FPS', '1 % low', 'Power', 'Per watt']);
    assert.deepEqual((await rows(tab)).map((r) => r.slice(0, 5)), [
      ['Efficient +180 MHz · 2820 MHz', '413 +4.1 %', '388 +4.5 %', '483 W −19 %', '0.85 +29 %'], ['Stock Reference', '396', '372', '598 W', '0.66']]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('every value of a result, its name, and Delete', async () => {
    const { api, sent } = service();
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    const tab = await openTab(page, h.url);
    const menu = async (/** @type {string} */ of, /** @type {string} */ item) => {
      await tab.getByRole('button', { name: `More for ${of}` }).click();
      await page.getByRole('menuitem', { name: item }).click();
    };
    const dialog = page.locator('dialog[open]');
    await menu('Efficient', 'All values');
    await dialog.waitFor();
    const all = await dialog.locator('tbody tr').evaluateAll((list) => list.map((tr) => [...tr.children].map((td) => td.textContent?.replace(/\s+/g, ' ').trim())));
    for (const row of [['Ray tracing', '322 fps', '318 fps', '+1.1 %'], ['Voltage', '915 mV', '1,032 mV', '−11 %'], ['GPU, highest', '59 °C', '67 °C', '−8 °C'], ['Busiest pin, highest', '6.7 A', '8.9 A', '−25 %']]) {
      assert.deepEqual(all.find((r) => r[0] === row[0]), row);
    }
    assert.match(await text(dialog.locator('dl')), /At its power limit No Measured for 48 s Driver 610\.74/);
    await page.keyboard.press('Escape');
    await dialog.waitFor({ state: 'detached' });

    await menu('Quiet evening', 'Rename…');
    await dialog.getByLabel('Name').fill('  Quiet, new fans ');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await tab.locator('.gpu-bench-title', { hasText: 'Quiet, new fans' }).waitFor();
    assert.deepEqual(sent[0], { method: 'PUT', path: '/api/gpu-bench/results/own-5', body: { name: 'Quiet, new fans' } });
    assert.equal((await rows(tab))[1][0], 'Quiet, new fans Quiet evening · 450 W · −50 mV');

    await menu('Before the undervolt', 'Delete…');
    assert.match(await text(dialog), /Delete “Before the undervolt”\?/);
    await dialog.getByRole('button', { name: 'Delete' }).click();
    await until(page, () => document.querySelectorAll('cd-gpu-bench cd-table tbody tr').length === 4);
    assert.equal(sent[1].method, 'DELETE');
    // Without a stock result that ran to its end, nothing is held against anything.
    assert.equal(await tab.locator('.gpu-bench-d').count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('results that can’t be read say why above the list', async () => {
    const { api } = service({ results: [], results_unread: { kind: 'set_aside', detail: 'results.json: EOF' } });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    const tab = await openTab(page, h.url);
    const note = tab.locator('[data-role="bench-unread"]');
    assert.match(await text(note), /couldn’t be read.*results\.json\.bad/);
    assert.ok(await note.evaluate((n) => !!(n.compareDocumentPosition(/** @type {Node} */ (document.querySelector('[data-role="no-bench-results"]'))) & Node.DOCUMENT_POSITION_FOLLOWING)), 'above the list');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Candela’s own: started, followed with its readings, stopped', async () => {
    const { api, sent, state } = service({ results: [] });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    const tab = await openTab(page, h.url);
    assert.equal(await text(tab.locator('[data-role="no-bench-results"]')), 'No results yet Run it at stock first, then again with your values.');
    // Few words: the rest is behind the "?".
    assert.ok((await text(tab)).split(' ').length < 25, await text(tab));
    await tab.getByRole('button', { name: 'About the benchmark' }).click();
    assert.match(await text(page.locator('.tip .tip-body')), /the same work every time \(1 min 36 s\).* writes nothing to the card/);
    await page.keyboard.press('Escape');

    await tab.getByRole('button', { name: 'Start benchmark' }).click();
    const live = tab.locator('[data-role="bench-live"]');
    await live.waitFor();
    assert.deepEqual(sent, [{ method: 'POST', path: '/api/gpu-bench/start', body: { card: ID, program: null } }]);
    assert.equal(await live.getByRole('progressbar').getAttribute('aria-valuetext'), '70 %');
    assert.match(await text(live), /^Candela’s benchmark Stop Ray tracing 70 % 30 s left FPS 322/);
    await live.locator('cd-run-charts').waitFor({ timeout: 8000 });
    // The charts say the power, the clock and the temperature: they aren't said twice.
    assert.equal(await live.locator('.gpu-bench-values dt').count(), 1);
    assert.equal(await tab.getByRole('button', { name: 'Start benchmark' }).count(), 0, 'one at a time');
    assert.deepEqual(await unnamedControls(page), []);
    await live.getByRole('button', { name: 'Stop' }).click();
    await tab.getByRole('button', { name: 'Start benchmark' }).waitFor({ timeout: 8000 });
    assert.equal(sent[1].path, '/api/gpu-bench/stop');
    // On another card: it can't start here, and says why.
    state.answer = { ...state.answer, running: { ...running(ID), card: 'other' }, cards: [...state.answer.cards, { id: 'other', name: 'Second card', can: true, why: null }] };
    await until(page, () => !!document.querySelector('cd-gpu-bench [data-role="bench-busy"]'), undefined, 8000);
    assert.equal(await text(tab.locator('[data-role="bench-busy"]')), 'A benchmark runs on Second card.');
    assert.equal(await tab.getByRole('button', { name: 'Start benchmark' }).isDisabled(), true);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a program: what to do in it, recorded without the run’s readings, finished; those not found lead to their makers', async () => {
    const { api, sent, state } = service({}, { '/api/gpu-test/samples': reply(404, { error: 'not found' }) });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    const tab = await openTab(page, h.url);
    assert.deepEqual((await tab.locator('cd-toolbar').first().locator('button, a').allInnerTexts()).map((x) => x.trim()), ['Start benchmark', 'FurMark 2', '3DMark', 'More', '?']);
    await tab.getByRole('button', { name: 'More programs' }).click();
    assert.deepEqual(await page.getByRole('menuitem').evaluateAll((x) => x.map((e) => e.textContent?.trim())), ['Unigine Superposition', 'Unigine Heaven', 'Unigine Valley', 'Cinebench', 'Quake II RTX']);
    await page.evaluate(() => { window.open = /** @type {any} */ ((/** @type {string} */ url) => { /** @type {any} */ (window).opened = url; return null; }); });
    await page.getByRole('menuitem', { name: 'Cinebench' }).click();
    assert.equal(await page.evaluate(() => /** @type {any} */ (window).opened), 'https://www.maxon.net/cinebench');
    assert.deepEqual(sent, [], 'nothing starts');

    await tab.getByRole('button', { name: 'Start 3DMark' }).click();
    const live = tab.locator('[data-role="bench-live"]');
    await live.locator('[data-role="bench-now"]').waitFor();
    assert.deepEqual(sent[0].body, { card: ID, program: '3dmark' });
    assert.equal(await text(live), '3DMark Stop Start the test in 3DMark now Candela records it by itself.');
    state.answer = { ...state.answer, running: program(ID, 'recording') };
    await live.getByRole('progressbar', { name: 'Recording 3DMark' }).waitFor({ timeout: 8000 });
    // A service without the run's readings: every value beside each other.
    assert.deepEqual(await live.locator('.gpu-bench-values > div').evaluateAll((x) => x.map((e) => e.textContent?.replace(/\s+/g, ' ').trim())), ['FPS187', 'Power453 W', 'Clock2,730 MHz', 'Temperature61 °C']);
    // One that Candela started itself is stopped, not finished: nothing of it is a result.
    state.answer = { ...state.answer, running: program(ID, 'recording', 'furmark2') };
    await live.getByRole('button', { name: 'Stop' }).waitFor({ timeout: 8000 });
    assert.equal(await text(live.locator('.kit-progress-detail')), 'Ends by itself after the test.');
    state.answer = { ...state.answer, running: program(ID, 'recording') };
    await live.getByRole('button', { name: 'Finish' }).click();
    await until(page, () => !document.querySelector('[data-role="bench-live"]'), undefined, 8000);
    assert.equal(sent[1].path, '/api/gpu-bench/stop');
    assert.deepEqual(real(problems).filter((p) => !/404/.test(p)), []);
    await context.close();
  });

  test('more programs than buttons, and a card Candela’s own can’t run on', async () => {
    const { api, sent } = service({ programs: programs(['furmark2', '3dmark', 'superposition', 'heaven']), cards: [{ id: ID, name: 'Card', can: false, why: 'this graphics card is too slow for the benchmark' }] });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    const tab = await openTab(page, h.url);
    assert.match(await text(tab.locator('[data-role="bench-cant"]')), /can’t run on this card this graphics card is too slow/);
    assert.equal(await tab.getByRole('button', { name: 'Start benchmark' }).isDisabled(), true);
    await tab.getByRole('button', { name: 'More programs' }).click();
    await page.getByRole('menuitem', { name: 'Unigine Heaven' }).click();
    await until(page, () => !!document.querySelector('[data-role="bench-live"]'), undefined, 8000);
    assert.deepEqual(sent[0].body, { card: ID, program: 'heaven' });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('without the module, from an older service and from another computer', async () => {
    for (const [more, says] of /** @type {[Record<string, unknown>, string][]} */ ([
      [{ '/api/status': { version: '0.2.0', optional_modules: [] }, '/api/gpu-tune': reply(404, { error: 'off' }) }, 'The benchmark comes with the GPU stability test, which is off. Open Modules'],
      [{ '/api/gpu-bench': reply(404, { error: 'not found' }) }, 'This version of the Candela service has no benchmark.'],
      [{ '/api/gpu-bench': reply(403, { error: 'only on this PC' }) }, 'The benchmark runs only from the PC Candela is on.'],
    ])) {
      const { api } = service({}, more);
      const { page, context } = await h.page({ width: 1440, height: 900, api });
      const tab = await openTab(page, h.url);
      assert.equal(await text(tab), says);
      await context.close();
    }
  });

  test('turned on by another window, it is there with the next status, not with the next look', async () => {
    const status = (/** @type {string[]} */ list) => ({ version: '0.2.0', optional_modules: list });
    const { api } = service({}, { '/api/status': status([]) });
    const { page, context } = await h.page({ width: 1440, height: 900, api });
    const tab = await openTab(page, h.url);
    await tab.locator('[data-role=bench-absent]').waitFor();
    /** @type {any} */ (api)['/api/status'] = status(['gpu_stability']);
    // The page's clock: well before the tab's own next look, 4 s after the last one.
    const took = await page.evaluate(async (/** @type {any} */ s) => {
      const { emit, store } = await import(new URL('js/core.js', document.baseURI).href);
      const el = /** @type {any} */ (document.querySelector('cd-gpu-bench'));
      const asks = () => performance.getEntriesByType('resource').filter((e) => e.name.endsWith('/api/gpu-bench')).length;
      const before = asks();
      store.status = s;
      const t = performance.now();
      emit('status', s);
      while (el.answer === 'absent' && performance.now() - t < 10000) await new Promise((r) => { setTimeout(r, 10); });
      return { ms: performance.now() - t, before };
    }, status(['gpu_stability']));
    assert.equal(took.before, 0, 'nothing asked while it was off');
    assert.ok(took.ms < 900, `${took.ms} ms`);
    await tab.getByRole('button', { name: 'Start benchmark' }).waitFor();
    await context.close();
  });
});
