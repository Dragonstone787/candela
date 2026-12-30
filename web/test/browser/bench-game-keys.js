// Measures the Games tab of the Keybinds page with a game the size of a real one (1,200
// actions in 30 groups: keyboard-service.js, bigGame) on the pretend service, so no
// Candela has to run: how long until the tab shows the game, and what one typed letter in
// its search costs.
//
//   npm run bench:game-keys -- [--runs=5] [--actions=1200] [--groups=30] [--throttle=1] [--width=1440]
//
// "Shows": from the address of the game to the frame after its last row is there, in a new
// window (the tab's files not loaded yet) and again in the same window. "A letter": from the
// key to the next frame, as the browser's event timing measures a key that is pressed
// (what a typist waits for), for each letter of "shields" and for each Backspace after it
// (the list growing back); "the list follows" is the time the list then needs to follow
// the search, from the search's change to the next frame (after the tab's pause for the
// typing): narrowed to "shields", and grown back to the whole game.
// Every figure is the median of the runs, with the lowest and highest behind it.

import { findChromium, findPlaywright, missing, start } from './harness.js';
import { bigGame, keyboardService } from './keyboard-service.js';
import { liveService, pretend, shows } from './site-service.js';

const args = process.argv.slice(2);
const opt = (/** @type {string} */ name, /** @type {string} */ other) => args.find((a) => a.startsWith(`--${name}=`))?.slice(name.length + 3) ?? other;
const RUNS = Number(opt('runs', '5'));
const ACTIONS = Number(opt('actions', '1200'));
const GROUPS = Number(opt('groups', '30'));
const THROTTLE = Number(opt('throttle', '1'));
const WIDTH = Number(opt('width', '1440'));
const WORD = 'shields';

const why = await missing();
if (why || !(await findPlaywright()) || !findChromium()) {
  console.log(`Benchmark skipped: ${why || 'no browser'}.`);
  process.exit(0);
}

const game = bigGame({ actions: ACTIONS, groups: GROUPS });
const h = await start({ boot: '/js/main.js' });

/** A window on the tab's service. */
async function open() {
  const svc = keyboardService({ games: { big: game } });
  const base = pretend();
  const api = new Proxy(base, { get: (t, k) => svc.api[/** @type {string} */ (k)] ?? t[/** @type {string} */ (k)] });
  const p = await h.page({ width: WIDTH, height: 900, api });
  if (THROTTLE > 1) await (await p.context.newCDPSession(p.page)).send('Emulation.setCPUThrottlingRate', { rate: THROTTLE });
  await liveService(p.page);
  await p.page.goto(`${h.url}/#/home`);
  await shows(p.page, 'home');
  return p;
}

/** The time from the game's address to the frame after all of its rows are there. @param {import('playwright-core').Page} page @param {number} rows */
const shown = (page, rows) => page.evaluate((n) => new Promise((done) => {
  const t0 = performance.now();
  const there = () => document.querySelectorAll('cd-keyboard-games > cd-section cd-list cd-item').length >= n;
  const end = () => requestAnimationFrame(() => setTimeout(() => done(performance.now() - t0), 0));
  location.hash = '#/keyboard/games/big';
  const watch = new MutationObserver(() => {
    if (!there()) return;
    watch.disconnect();
    end();
  });
  watch.observe(document.body, { childList: true, subtree: true });
}), rows);

/** The longest key event's time (key to next frame) while `act` runs, and the list's time to follow. @param {import('playwright-core').Page} page @param {() => Promise<void>} act */
async function keys(page, act) {
  await page.evaluate(() => {
    const w = /** @type {any} */ (window);
    w.benchKeys = [];
    w.benchList = [];
    w.benchObserver?.disconnect();
    w.benchObserver = new PerformanceObserver((list) => {
      for (const e of list.getEntries()) if (['keydown', 'keypress', 'keyup'].includes(e.name)) w.benchKeys.push(e);
    });
    w.benchObserver.observe({ type: 'event', durationThreshold: 16, buffered: false });
    // When the search reaches the list: from the change of the tab's query to the next frame.
    const tab = /** @type {any} */ (document.querySelector('cd-keyboard-games'));
    if (!w.benchHooked) {
      w.benchHooked = true;
      let query = tab.query;
      const update = tab.update.bind(tab);
      tab.update = (/** @type {any} */ changed) => {
        const t0 = performance.now();
        update(changed);
        if (tab.query !== query) {
          query = tab.query;
          requestAnimationFrame(() => setTimeout(() => w.benchList.push(performance.now() - t0), 0));
        }
      };
    }
  });
  await act();
  // The tab's pause and the list's work, slower on a slower processor.
  await page.waitForTimeout(400 * THROTTLE);
  return page.evaluate(() => {
    const w = /** @type {any} */ (window);
    // One entry for each key and kind; the time a key waited for its frame is the longest of its events.
    const byKey = new Map();
    for (const e of w.benchKeys) byKey.set(e.startTime, Math.max(byKey.get(e.startTime) ?? 0, e.duration));
    return { key: [...byKey.values()], list: w.benchList };
  });
}

const median = (/** @type {number[]} */ xs) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)] ?? 0;
const say = (/** @type {number[]} */ xs) => (xs.length ? `${median(xs).toFixed(0)} ms (${Math.min(...xs).toFixed(0)}–${Math.max(...xs).toFixed(0)})` : '–');

const rows = game.actions.length;
/** @type {Record<string, number[]>} */
const got = { cold: [], warm: [], letter: [], letterMax: [], back: [], backMax: [], narrow: [], widen: [] };
for (let run = 0; run < RUNS; run++) {
  const { page, context } = await open();
  got.cold.push(await shown(page, rows));
  await page.evaluate(() => { location.hash = '#/home'; });
  await shows(page, 'home');
  got.warm.push(await shown(page, rows));
  const search = page.getByRole('searchbox', { name: 'Search the actions' });
  await search.focus();
  const typed = await keys(page, async () => {
    for (const ch of WORD) {
      await page.keyboard.press(ch);
      await page.waitForTimeout(120);
    }
  });
  const back = await keys(page, async () => {
    for (let i = 0; i < WORD.length; i++) {
      await page.keyboard.press('Backspace');
      await page.waitForTimeout(120);
    }
  });
  // A key whose time stayed under the threshold counts as 16 ms.
  const pad = (/** @type {number[]} */ xs) => [...xs, ...Array(Math.max(0, WORD.length - xs.length)).fill(16)];
  got.letter.push(median(pad(typed.key)));
  got.letterMax.push(Math.max(16, ...typed.key));
  got.back.push(median(pad(back.key)));
  got.backMax.push(Math.max(16, ...back.key));
  got.narrow.push(Math.max(0, ...typed.list));
  got.widen.push(Math.max(0, ...back.list));
  await context.close();
}
await h.close();

console.log(`A game of ${rows} actions in ${GROUPS} groups, ${WIDTH} px, processor ${THROTTLE > 1 ? `${THROTTLE}× slower` : 'as it is'}, ${RUNS} runs:`);
console.log(`  shows, a new window      ${say(got.cold)}`);
console.log(`  shows, the same window   ${say(got.warm)}`);
console.log(`  a letter typed           ${say(got.letter)}, the slowest of each run ${say(got.letterMax)}`);
console.log(`  a Backspace              ${say(got.back)}, the slowest of each run ${say(got.backMax)}`);
console.log(`  the list follows         narrowed ${say(got.narrow)}, the whole game again ${say(got.widen)}`);
