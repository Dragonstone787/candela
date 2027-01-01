// @ts-check
// Monitor › Game sessions (js/pages/sensors-games.js, sensors-session.js, game-sessions.js)
// in a browser, against a faked service (sessions-service.js): the list and an empty
// one, a session beside the last time and its graphs, one the history no longer has,
// the offer to measure the frame rate, recording by hand, deleting, the keyboard and
// a phone; and a game's last sessions where the Games page shows them.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { packProblems, skipReason, start, unnamedControls, until } from './harness.js';
import { service, SESSIONS, session } from './sessions-service.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();
const LIST = '#/monitor/games';
const DIALOG = 'dialog.dlg:modal, cd-dialog dialog:modal';

/** Each row as it reads: its name, when, and its values by column. @param {import('playwright-core').Page} page */
const rows = (page) => page.evaluate(() => [...document.querySelectorAll('cd-mon-games .gs-row')].map((r) => [
  r.querySelector('b')?.textContent, ...[...r.querySelectorAll('.gs-v[data-k]')].map((v) => v.textContent?.replace(/\s+/g, ' ').trim())]));
/** The figures of a session's table as one sees them: name, this time, last time, difference. @param {import('playwright-core').Page} page */
const figures = (page) => page.evaluate(() => Object.fromEntries([...document.querySelectorAll('.gs-table tr[data-figure]')].map((r) => [
  /** @type {HTMLElement} */ (r).dataset.figure, [...r.querySelectorAll('td')].map((d) => {
    const seen = /** @type {HTMLElement} */ (d.cloneNode(true));
    seen.querySelectorAll('.vh').forEach((x) => x.remove());
    return seen.textContent?.replace(/\s+/g, ' ').trim();
  })])));

describe('the game sessions', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  test('the list, newest first, from the link in the Monitor’s header; a value nobody measured is left out', async () => {
    const { page, problems, context } = await h.page({ width: 1300, api: service().api });
    await page.goto(`${h.url}/#/monitor`);
    await page.locator('.mon-head a', { hasText: 'Game sessions' }).click();
    await page.waitForSelector('cd-mon-games .gs-row');
    assert.deepEqual(await rows(page), [
      ['War Thunder', 'fps 118', '1 % low 84', 'GPU 71 °C', 'CPU 72 °C', 'Power 329 W'],
      ['Kingdom Come: Deliverance II', 'GPU 74 °C', 'CPU 81 °C', 'Power 268 W'],
      ['War Thunder', 'fps 109', '1 % low 71', 'GPU 75 °C', 'CPU 72 °C', 'Power 368 W'],
      ['Cinebench', 'GPU 71 °C', 'CPU 72 °C', 'Power 329 W'],
      ['War Thunder', 'fps 118', '1 % low 84', 'GPU 71 °C', 'CPU 72 °C', 'Power 329 W'],
    ]);
    const first = await page.locator('cd-mon-games .gs-row small').first().textContent();
    assert.match(String(first), /^Yesterday, .+ · 1 h 52 min$/);
    assert.equal(await page.title(), 'Game sessions – Monitor – Candela');
    assert.deepEqual(await unnamedControls(page), []);
    await page.keyboard.press('Escape');
    await until(page, () => location.hash === '#/monitor' && !document.querySelector('cd-mon-games dialog:modal'));
    assert.deepEqual(problems, []);
    await context.close();
  });

  for (const scheme of /** @type {const} */ (['light', 'dark'])) {
    test(`${scheme}: a session beside the last time the same game ran, better and worse in words, its graphs over just its time`, async () => {
      const list = SESSIONS(), s = service({ sessions: list });
      /** @type {URLSearchParams[]} */
      const asked = [];
      const history = s.api['/api/history'];
      s.api['/api/history'] = (/** @type {any} */ r) => { asked.push(r.query); return history(r); };
      const { page, problems, context } = await h.page({ width: 1300, scheme, api: s.api });
      await page.goto(`${h.url}/${LIST}/${list[0].id}`);
      await page.waitForSelector('.gs-graph cd-graph');
      const f = await figures(page);
      assert.deepEqual(f.fps, ['118 fps', '109 fps', '+9 better']);
      assert.deepEqual(f.low01, ['61 fps', '40 fps', '+21 better']);
      assert.deepEqual(f.under60, ['0.4 %', '3 %', '−2.6 better']);
      assert.deepEqual(f.gpu, ['71 °C', '75 °C', '−4 better']);
      assert.deepEqual(f.cpu, ['72 °C', '72 °C', 'same']);
      assert.deepEqual(f.gpuPower, ['241 W', '280 W', '−39'], 'less power is neither');
      // The sign as words for a screen reader, and against which day it is.
      const gpu = page.locator('.gs-heads [data-figure="gpu"]');
      assert.equal(await gpu.locator('dt').textContent(), 'GPU at most');
      assert.equal(await gpu.locator('.gs-diff .vh').textContent(), '4 °C less');
      assert.match(String(await gpu.locator('.gs-diff').getAttribute('title')), /^against (?!Today|Yesterday)\S/);
      assert.match(String(await page.locator('.gs-head .gs-quiet').first().textContent()), /^Compared with (?!Today|Yesterday)\S/);
      assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll('.gs-graph h3')].map((x) => x.textContent)), ['Frame rate', 'Temperatures', 'Power', 'Load']);
      // What else happened then, in a list of its own; the game's own start and end aren't told again.
      await page.waitForSelector('cd-mon-session cd-mon-events h3');
      assert.deepEqual(await page.locator('cd-mon-session .mon-ev-text').allTextContents(), ['Profile Quiet, chosen by hand']);
      // Its own stretch, not the last hours.
      assert.deepEqual([Number(asked[0].get('from')), Number(asked[0].get('to'))], [list[0].begin, list[0].end]);
      assert.deepEqual(await page.evaluate(() => { const g = /** @type {any} */ (document.querySelector('.gs-graph cd-graph')); return [g.from, g.to]; }), [list[0].begin, list[0].end]);
      assert.match(String(await page.locator('.gs-tools a').getAttribute('href')), new RegExp(`^/api/history/export\\?readings=game\\.fps,gpu\\.temp,.*from=${list[0].begin}&to=${list[0].end}&session=${list[0].id}$`));
      assert.equal(await page.locator('.gs-head [data-part="changed"]').textContent(), 'Since then: driver 576.02 → 581.15, preset Default → Quiet');
      assert.equal(await page.locator('cd-mon-games h2').first().textContent(), 'War Thunder');
      assert.deepEqual(await unnamedControls(page), []);
      // To the one it is compared with, which has an older one of its own; and back.
      await page.locator('.gs-head a').click();
      await until(page, () => document.querySelector('.gs-table [data-figure="fps"] td')?.textContent === '109 fps');
      assert.deepEqual((await figures(page)).gpu, ['75 °C', '71 °C', '+4 worse']);
      assert.equal(await page.locator('.gs-head [data-part="changed"]').count(), 0, 'not known of the one before it');
      await page.locator('.gs-bar a', { hasText: 'All sessions' }).click();
      await page.waitForSelector('cd-mon-games .gs-row');
      assert.deepEqual(problems, []);
      await context.close();
    });
  }

  test('older than the history: the figures alone, and why; one that is gone says so', async () => {
    const { page, problems, context } = await h.page({ width: 1300, api: service().api });
    await page.goto(`${h.url}/${LIST}/old`);
    await page.locator('.gs-quiet', { hasText: 'No graphs: the history goes back 4 days.' }).waitFor();
    assert.equal(await page.locator('.gs-graph').count(), 0);
    assert.equal(await page.locator('.gs-tools a').count(), 0, 'nothing to export');
    assert.deepEqual((await figures(page)).fps, ['118 fps'], 'nothing before it');
    assert.deepEqual(problems, []);
    await context.close();

    const s = service();
    s.api[`/api/sessions/${'nope'}`] = s.api['/api/sessions/old'];
    s.state.list = s.state.list.filter((x) => x.id !== 'old');
    const gone = await h.page({ width: 1300, api: s.api });
    await gone.page.goto(`${h.url}/${LIST}/nope`);
    await gone.page.locator('cd-empty', { hasText: 'This session is no longer there' }).waitFor();
    await gone.context.close();
  });

  test('without a frame rate, measuring it is offered: taken it is on, turned down it stays away, and the menu has it', async () => {
    const one = session(1, { frames: undefined }), s = service({ sessions: [one] });
    const { page, problems, calls, context } = await h.page({ width: 1300, api: s.api });
    await page.goto(`${h.url}/${LIST}/${one.id}`);
    await page.waitForSelector('.gs-offer');
    assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll('.gs-graph h3')].map((x) => x.textContent)), ['Temperatures', 'Power', 'Load']);
    await page.locator('.gs-offer button[aria-haspopup="dialog"]').click();
    await page.locator('.tip', { hasText: 'administrator rights' }).waitFor();
    await page.keyboard.press('Escape');
    await page.locator('.gs-offer [role="switch"], .gs-offer input').first().click();
    await until(page, () => !document.querySelector('.gs-offer'));
    assert.deepEqual(calls.filter((c) => c.method === 'PUT').map((c) => c.body), [{ game_frames: true }]);
    await page.locator('.gs-quiet', { hasText: 'No frame rate was measured.' }).waitFor();
    // Off again from the list's menu; there the offer is back, and turned down it is gone for good.
    await page.goto(`${h.url}/${LIST}`);
    await page.locator('cd-mon-sessions cd-menu cd-button').first().click();
    await page.locator('.kit-menu-item', { hasText: 'Measure the frame rate' }).click();
    await page.waitForSelector('.gs-offer');
    assert.equal(s.state.frames.measured, false);
    await page.locator('.gs-offer > cd-button button').click();
    await until(page, () => !document.querySelector('.gs-offer'));
    await page.reload();
    await page.waitForSelector('cd-mon-games .gs-row');
    assert.equal(await page.locator('.gs-offer').count(), 0);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('where it can’t be measured nothing is offered; wanted but not possible it says why', async () => {
    const list = [session(1, { frames: undefined })];
    const linux = await h.page({ width: 1300, api: service({ sessions: list, frames: { supported: false, problem: 'only on Windows' } }).api });
    await linux.page.goto(`${h.url}/${LIST}`);
    await linux.page.waitForSelector('cd-mon-games .gs-row');
    assert.equal(await linux.page.locator('.gs-offer, cd-mon-games cd-note').count(), 0);
    await linux.context.close();
    const denied = await h.page({ width: 1300, api: service({ sessions: list, frames: { measured: true, problem: 'It needs administrator rights' } }).api });
    await denied.page.goto(`${h.url}/${LIST}`);
    await denied.page.locator('cd-mon-games cd-note', { hasText: 'It needs administrator rights' }).waitFor();
    await denied.context.close();
  });

  test('nothing yet, and the history off: it says so, and switches it on', async () => {
    const empty = await h.page({ width: 1300, api: service({ sessions: [] }).api });
    await empty.page.goto(`${h.url}/${LIST}`);
    await empty.page.locator('cd-empty', { hasText: 'No game sessions yet' }).waitFor();
    assert.deepEqual(empty.problems, []);
    await empty.context.close();
    const s = service({ sessions: [], enabled: false });
    const { page, problems, context } = await h.page({ width: 1300, api: s.api });
    await page.goto(`${h.url}/${LIST}`);
    await page.locator('cd-note', { hasText: 'The history is off' }).waitFor();
    assert.equal(await page.locator('cd-button[label="Record now"] button').isDisabled(), true);
    await page.locator('cd-note button', { hasText: 'Switch it on' }).click();
    await page.waitForSelector('cd-empty');
    assert.equal(s.state.enabled, true);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('recording by hand: named, running in the list, stopped, and opened', async () => {
    const s = service({ sessions: [session(1)] });
    const { page, problems, calls, context } = await h.page({ width: 1300, api: s.api });
    await page.goto(`${h.url}/${LIST}`);
    await page.locator('cd-button[label="Record now"] button').click();
    await page.locator(DIALOG).waitFor();
    await page.keyboard.type('Cinebench');
    await page.keyboard.press('Enter');
    await page.locator('.gs-row', { hasText: 'Running' }).waitFor();
    assert.deepEqual(calls.filter((c) => c.path === '/api/sessions/start').map((c) => c.body), [{ name: 'Cinebench' }]);
    assert.equal(await page.locator('cd-button[label="Record now"]').count(), 0);
    await page.locator('cd-button[label="Stop recording"] button').click();
    await until(page, () => location.hash === '#/monitor/games/now' && document.querySelector('cd-mon-games h2')?.textContent === 'Cinebench');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('deleting one from its page and all from the menu, each after asking', async () => {
    const s = service();
    const { page, problems, context } = await h.page({ width: 1300, api: s.api });
    await page.goto(`${h.url}/${LIST}/other`);
    await page.locator('.gs-tools button', { hasText: 'Delete…' }).click();
    await page.locator(DIALOG).locator('button', { hasText: 'Delete' }).click();
    await page.waitForSelector('cd-mon-games .gs-row');
    assert.deepEqual((await rows(page)).map((r) => r[0]), ['War Thunder', 'War Thunder', 'Cinebench', 'War Thunder']);
    await page.locator('cd-mon-sessions cd-menu cd-button').first().click();
    await page.locator('.kit-menu-item', { hasText: 'Delete all…' }).click();
    await page.locator(DIALOG).locator('button', { hasText: 'Cancel' }).click();
    assert.equal(s.state.list.length, 4);
    await page.locator('cd-mon-sessions cd-menu cd-button').first().click();
    await page.locator('.kit-menu-item', { hasText: 'Delete all…' }).click();
    await page.locator(DIALOG).locator('button', { hasText: 'Delete' }).click();
    await page.waitForSelector('cd-empty');
    assert.equal(s.state.list.length, 0);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('by the keyboard: Tab to a row, Enter opens it, the focus stays in the sheet, Escape closes it', async () => {
    const { page, problems, context } = await h.page({ width: 1300, api: service().api });
    await page.goto(`${h.url}/${LIST}`);
    await page.waitForSelector('cd-mon-games .gs-row');
    for (let i = 0; i < 20 && !(await page.evaluate(() => document.activeElement?.classList.contains('gs-row'))); i++) await page.keyboard.press('Tab');
    assert.equal(await page.evaluate(() => document.activeElement?.querySelector('b')?.textContent), 'War Thunder');
    await page.keyboard.press('Enter');
    await page.waitForSelector('.gs-table');
    await page.keyboard.press('Tab');
    assert.ok(await page.evaluate(() => !!document.activeElement?.closest('cd-mon-games dialog')));
    await page.keyboard.press('Escape');
    await until(page, () => location.hash === '#/monitor');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('on a phone: a row’s values on one line under its name, the figures in four columns, nothing wider than the screen', async () => {
    const { page, problems, context } = await h.page({ width: 390, height: 844, touch: true, api: service().api });
    const wide = () => page.evaluate(() => [...document.querySelectorAll('cd-mon-games .kit-sheet-body *')].filter((e) => e.getBoundingClientRect().right > innerWidth + 0.5 && !e.closest('.vh') && getComputedStyle(e).position !== 'absolute').map((e) => `${e.tagName}.${e.className}`));
    await page.goto(`${h.url}/${LIST}`);
    await page.waitForSelector('cd-mon-games .gs-row');
    const lines = await page.evaluate(() => [...document.querySelectorAll('cd-mon-games .gs-row')].map((r) => new Set([...r.querySelectorAll('.gs-v[data-k]')].map((v) => Math.round(v.getBoundingClientRect().bottom / 6))).size));
    assert.deepEqual(lines, [1, 1, 1, 1, 1]);
    assert.deepEqual(await wide(), []);
    await page.locator('cd-mon-games .gs-row').first().tap();
    await page.waitForSelector('.gs-graph cd-graph');
    assert.deepEqual(await wide(), []);
    assert.deepEqual(await packProblems(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });
});

/* ─── A game's last sessions, where the Games page shows the game ─── */

const GAMES = [
  { id: 'wt', name: 'War Thunder', source: 'builtin', module: 'war_thunder', module_installed: true, installed: true, enabled: true, needs_setup: false, process: 'aces.exe', steam_app: 236390, icon: null, cover: null, hero: null, logo: null },
  { id: 'cs2', name: 'Counter-Strike 2', source: 'template', installed: true, process: 'cs2.exe', steam_app: 730, icon: null, cover: null },
];

describe('a game’s last sessions', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(() => h?.close());

  /** The whole website with two games, one of them played. @param {{ width: number, scheme?: 'light' | 'dark' }} o */
  async function site({ width, scheme = 'light' }) {
    const program = (/** @type {typeof GAMES[number]} */ g) => ({ process: g.process, name: g.name, sources: ['candela', 'steam'], steam_app: g.steam_app, icon: null, running: false, others: [] });
    const api = pretend({
      ...service().api,
      '/api/games/catalog': { games: GAMES },
      '/api/games': { games: [{ id: 'wt', name: 'War Thunder', kind: 'builtin', status: { game: 'wt', running: false, in_match: false, detail: null, info: {} }, signals: [], events: [], values: {}, diagnostics: { log: [], last_error: null } }], recent_events: [] },
      '/api/programs': { front: null, running: [], games: GAMES.map(program) },
    });
    const { page, problems, context } = await h.page({ width, height: 900, scheme, api });
    await liveService(page);
    return { page, problems, context };
  }
  /** Each row as it reads. @param {import('playwright-core').Page} page */
  const last = (page) => page.evaluate(() => [...document.querySelectorAll('cd-game-sessions .gs-row')].map((r) => [...r.querySelectorAll('.gs-v[data-k]')].map((v) => v.textContent?.replace(/\s+/g, ' ').trim()).join(', ')));

  test('its page and its sheet in the library show the last three, without its name, each a link to the session', async () => {
    const { page, problems, context } = await site({ width: 1300, scheme: 'dark' });
    const three = ['fps 118, 1 % low 84, GPU 71 °C, CPU 72 °C, Power 329 W', 'fps 109, 1 % low 71, GPU 75 °C, CPU 72 °C, Power 368 W', 'fps 118, 1 % low 84, GPU 71 °C, CPU 72 °C, Power 329 W'];
    await page.goto(`${h.url}/#/games/wt`);
    await shows(page, 'games');
    await page.waitForSelector('cd-game-sessions cd-card .gs-row');
    assert.deepEqual(await last(page), three);
    assert.match(String(await page.locator('cd-game-sessions .gs-row b').first().textContent()), /^Yesterday, /);
    await page.goto(`${h.url}/#/games/this-pc/aces.exe`);
    await page.waitForSelector('cd-sheet.glib-sheet .gs-row');
    assert.deepEqual(await last(page), three);
    assert.deepEqual(await unnamedControls(page), []);
    await page.locator('cd-sheet.glib-sheet .gs-row').first().click();
    await until(page, () => location.hash.startsWith('#/monitor/games/') && !!document.querySelector('.gs-table'), undefined, 8000);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a game never played shows nothing of it; 390 px: nothing wider than the window', async () => {
    const { page, problems, context } = await site({ width: 390 });
    await page.goto(`${h.url}/#/games/this-pc/cs2.exe`);
    await page.waitForSelector('cd-sheet.glib-sheet [data-part="details"]');
    await page.evaluate(() => new Promise((ok) => setTimeout(ok, 300)));
    assert.equal(await page.locator('cd-sheet.glib-sheet [data-part="sessions"]').count(), 0);
    await page.goto(`${h.url}/#/games/this-pc/aces.exe`);
    await page.waitForSelector('cd-sheet.glib-sheet .gs-row');
    const wide = await page.evaluate(() => [...document.querySelectorAll('cd-game-sessions *')].filter((e) => e.getBoundingClientRect().right > innerWidth + 0.5).map((e) => e.className));
    assert.deepEqual(wide, []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
