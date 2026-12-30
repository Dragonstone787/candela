// The LEDs' colours come 30 times a second: a page that shows no LEDs tells the
// service so (core.js, drawLeds), and one that does gets them at once.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();
const wait = (/** @type {number} */ ms) => new Promise((ok) => { setTimeout(ok, ms); });

describe('LEDs over the live connection', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('only while a page shows some', async () => {
    let gen = 1;
    let layouts = 0;
    const layout = () => { layouts++; return { gen, canvas: [1000, 600], devices: [], leds: [] }; };
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api: pretend({ '/api/layout': layout }) });
    const live = await liveService(page);
    const told = () => live.said.filter((m) => m.type === 'leds').map((m) => m.on);
    /** @param {boolean[]} want @param {number} [ms] */
    const until = async (want, ms = 4000) => {
      for (const end = Date.now() + ms; Date.now() < end && told().length < want.length;) await wait(30);
      assert.deepEqual(told(), want);
    };
    /** @param {string} hash @param {string} name */
    const go = async (hash, name) => { await page.evaluate((x) => { location.hash = x; }, hash); await shows(page, name); };

    await page.goto(`${h.url}/#/lighting/layout`);
    await shows(page, 'lighting');
    await wait(2500);
    assert.deepEqual(told(), [], 'they come without a word');

    // Through a page without LEDs and back: nothing is said on the way.
    await go('#/games', 'games');
    await go('#/lighting/layout', 'lighting');
    await wait(2500);
    assert.deepEqual(told(), []);

    await go('#/games', 'games');
    await until([false]);
    // LEDs that moved meanwhile: the status says so.
    const before = layouts;
    gen = 2;
    live.send({ type: 'status', layout_gen: 2 });
    for (let i = 0; i < 60 && layouts === before; i++) await wait(50);
    assert.equal(layouts, before + 1, 'the layout is read again');

    await go('#/lighting/layout', 'lighting');
    await until([false, true], 1000);

    // A new connection starts with them, until the page says no again.
    await go('#/games', 'games');
    await until([false, true, false]);
    live.refuse(true);
    await wait(200);
    live.refuse(false);
    await until([false, true, false, false], 8000);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
