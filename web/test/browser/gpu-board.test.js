// The ROG Astral RTX 5090's board on the GPU page, and "Find which sensor is
// which" (<cd-sensor-finder>): each sensor chip's one temperature written
// beside it (the word the service shows there, a guess inside a pair until the
// owner finds which is which);
// the owner picks a spot (from the list, or its ring on the board), records the
// eight board words, warms the spot, sees which word rose most (large, the
// others ranked below), places it there (saved per card model,
// `PUT /api/gpu/board-sensors/{model}`), and the map then draws that word at
// its spot, solid. The board stays in view all the while, held at the top
// above the steps (the map is in the live side, a column of its own). With all eight placed
// the map says so; the placing copies as text and can be forgotten. Readings
// here are made up and change when the test says, as a hair dryer would
// change them.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, start } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';
import { CARDS, IDLE, boardWords } from './gpu-cards.js';

const skip = await skipReason();

/** Every word at its spot, as an owner who placed them all would have it. */
const ALL = { w0: 'SU317', w7: 'SU310', w1: 'SU316', w3: 'SU315', w2: 'SU314', w5: 'SU313', w4: 'SU311', w6: 'SU312' };

/** The map's "?" while the owner has found none of the sensors. */
const GUESSED = 'The board’s sensors come in pairs, and which of the two is which is mostly a guess. “Find which sensor is which” settles it.';

/** What the map and the finder show, read in the page. */
function read() {
  const text = (/** @type {Element | null | undefined} */ e) => (e?.textContent ?? '').replace(/\s+/g, ' ').trim();
  const m = document.querySelector('.gpu-card[data-gpu="astral8"] cd-gpu-map');
  const svg = m?.querySelector('svg.kit-gmap-board');
  const f = m?.querySelector('cd-sensor-finder');
  const box = (/** @type {Element} */ r) => ['x', 'y', 'width', 'height'].map((a) => Number(r.getAttribute(a)));
  const boxes = [...(svg?.querySelectorAll('.kit-gmap-tagback') ?? [])].map(box);
  const rings = [...(svg?.querySelectorAll('.kit-gmap-ring') ?? [])].map((c) => [Number(c.getAttribute('cx')), Number(c.getAttribute('cy'))]);
  let overlaps = 0;
  boxes.forEach((a, i) => { for (const b of boxes.slice(i + 1)) if (a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]) overlaps++; });
  const values = [...(svg?.querySelectorAll('.kit-gmap-tag') ?? [])].map((v) => v.getBoundingClientRect().height).filter((x) => x > 0);
  const stage = m?.querySelector('.kit-gmap-stage')?.getBoundingClientRect();
  const fr = f?.getBoundingClientRect();
  const ring = (/** @type {string} */ spot) => svg?.querySelector(`.kit-gmap-chipspot[data-spot="${spot}"] .kit-gmap-ring`)?.getBoundingClientRect();
  const inView = (/** @type {DOMRect | undefined} */ r) => !!r && r.top >= 0 && r.bottom <= innerHeight && r.height > 0;
  const place = f?.querySelector('[data-role="finder-place"]')?.getBoundingClientRect();
  return {
    board: m?.querySelector('figure.kit-gmap')?.getAttribute('data-board') ?? null,
    find: !!m?.querySelector('[data-role="find-sensors"]'),
    finder: !!f,
    step: f?.querySelector('.kit-finder')?.getAttribute('data-step') ?? null,
    spot: /** @type {any} */ (f?.querySelector('cd-select[data-role="finder-spot"]'))?.value ?? null,
    steps: text(f?.querySelector('.kit-finder-steps')),
    target: text(f?.querySelector('[data-role="finder-target"]')),
    lead: text(f?.querySelector('[data-role="finder-lead"]')),
    rises: [...(f?.querySelectorAll('[data-role="finder-rises"] li') ?? [])].map((li) => `${text(li.querySelector('.kit-finder-w'))} ${text(li.querySelector('.kit-finder-d'))}`),
    time: text(f?.querySelector('[data-role="finder-time"]')),
    verdict: text(f?.querySelector('[data-role="finder-verdict"]')),
    state: f?.querySelector('[data-role="finder-verdict"]')?.getAttribute('data-state') ?? null,
    place: f?.querySelector('[data-role="finder-place"]')?.getAttribute('label') ?? null,
    placeOff: f?.querySelector('[data-role="finder-place"] button')?.hasAttribute('disabled') ?? null,
    note: text(f?.querySelector('[data-role="finder-note"]')),
    error: text(f?.querySelector('.kit-finder-error')),
    count: text(f?.querySelector('[data-role="finder-count"]')),
    focus: [...(svg?.querySelectorAll('.kit-gmap-chipspot[data-focus]') ?? [])].map((g) => g.getAttribute('data-spot')),
    placed: Object.fromEntries([...(svg?.querySelectorAll('.kit-gmap-chipspot[data-placed]') ?? [])].map((g) => [g.getAttribute('data-placed'), g.getAttribute('data-spot')])),
    /** Each chip's word as shown, "?" where its place in the pair is a guess. */
    words: Object.fromEntries([...(svg?.querySelectorAll('.kit-gmap-chipspot') ?? [])].map((g) => [g.getAttribute('data-spot'), `w${g.getAttribute('data-word')}${g.hasAttribute('data-guess') ? '?' : ''}`])),
    /** Each chip's temperature as written beside it. */
    tags: Object.fromEntries([...(svg?.querySelectorAll('.kit-gmap-chipspot') ?? [])].map((g) => [g.getAttribute('data-spot'), text(g.querySelector('.kit-gmap-tag'))])),
    /** While the finder is open, the ring of a chip whose word the owner hasn't found is dashed; a found one's, or the one to warm, solid. */
    dashed: [...(svg?.querySelectorAll('.kit-gmap-chipspot .kit-gmap-ring') ?? [])].filter((c) => getComputedStyle(c).strokeDasharray !== 'none').length,
    picks: [...(m?.querySelectorAll('button.kit-gmap-pick') ?? [])].map((b) => `${b.getAttribute('data-spot')}${b.getAttribute('aria-pressed') === 'true' ? '*' : ''}`),
    /** The steps beside the board (a wide card) or under it. */
    beside: !!stage && !!fr && fr.left >= stage.right - 0.5,
    /** With the place button on screen, the board and the ring of the spot warmed are too. */
    boardInView: inView(place) ? inView(stage) && inView(ring('SU313')) : null,
    overlaps,
    ringClashes: boxes.reduce((n, [x, y, w, h]) => n + rings.filter(([cx, cy]) => cx > x && cx < x + w && cy > y && cy < y + h).length, 0),
    /** On screen, in px: the least room between a temperature and its own chip's ring, and between two temperatures. */
    room: (() => {
      if (!svg) return null;
      const k = svg.getBoundingClientRect().width / /** @type {SVGSVGElement} */ (svg).viewBox.baseVal.width;
      const apart = (/** @type {number[]} */ [ax, ay, aw, ah], /** @type {number[]} */ [bx, by, bw, bh]) => Math.hypot(Math.max(bx - (ax + aw), ax - (bx + bw), 0), Math.max(by - (ay + ah), ay - (by + bh), 0));
      const own = [...svg.querySelectorAll('.kit-gmap-chipspot')].filter((g) => g.querySelector('.kit-gmap-tagback')).map((g) => {
        const c = /** @type {Element} */ (g.querySelector('.kit-gmap-ring'));
        const [cx, cy, r] = ['cx', 'cy', 'r'].map((a) => Number(c.getAttribute(a)));
        return apart(box(/** @type {Element} */ (g.querySelector('.kit-gmap-tagback'))), [cx, cy, 0, 0]) - r;
      });
      const between = boxes.flatMap((a, i) => boxes.slice(i + 1).map((b) => apart(a, b)));
      return { chip: Math.round(Math.min(...own) * k * 10) / 10, tags: Math.round(Math.min(...between) * k * 10) / 10 };
    })(),
    smallest: values.length ? Math.min(...values) : null,
    /** What the map's "?" says of the places. */
    about: String((/** @type {any} */ (m?.querySelector('cd-help'))?.text ?? [])[1] ?? ''),
    caption: text(m?.querySelector('figcaption')),
    head: text(document.querySelector('.gpu-card[data-gpu="astral8"] .gpu-board-head')),
    wide: document.documentElement.scrollWidth - innerWidth,
    finderOver: (() => { const c = document.querySelector('.gpu-card[data-gpu="astral8"]')?.getBoundingClientRect(); const b = f?.getBoundingClientRect(); return !!c && !!b && (b.left < c.left - 0.5 || b.right > c.right + 0.5); })(),
  };
}

describe('the Astral RTX 5090’s board and its sensor finder', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(() => h?.close());

  for (const [width, scheme] of /** @type {const} */ ([[1440, 'light'], [390, 'dark']])) {
    test(`${width} px, ${scheme}: warm a spot, see the word that rose, place it; all eight placed, copied, forgotten`, async () => {
      // The service: the card's words now, and what the owner placed.
      const now = [...IDLE];
      /** @type {Record<string, string>} */
      let placed = {};
      /** @type {unknown[]} */
      const saved = [];
      let refuse = false;
      const gpus = () => ({ gpus: [{ ...CARDS.astral8, power_detector: { ...CARDS.astral8.power_detector, board: boardWords(now, placed) } }], presets: {}, profile_presets: {}, apply_at_start: false });
      const put = (/** @type {{ body: any }} */ { body }) => {
        saved.push(body);
        if (refuse) return reply(400, { error: 'SU999 isn’t on this board' });
        placed = { ...body.placed };
        return { model: '1043:89E3', placed };
      };
      const { page, problems, context } = await h.page({
        width, height: 1000, scheme,
        api: pretend({ '/api/gpu': gpus, 'PUT /api/gpu/board-sensors/1043%3A89E3': put, 'PUT /api/gpu/board-sensors/1043:89E3': put }),
      });
      await liveService(page);
      await page.addInitScript(() => {
        Object.defineProperty(navigator, 'clipboard', { value: { writeText: async (/** @type {string} */ t) => { /** @type {any} */ (window).copied = t; } } });
      });
      await page.goto(`${h.url}/#/performance/astral8`);
      await shows(page, 'performance');
      // In a narrow window the map is behind the strip's Readings.
      if (width < 820) await page.locator('.gpu-card[data-gpu="astral8"] [data-role="readings"] button').click();
      await page.waitForFunction(() => !!document.querySelector('.gpu-card[data-gpu="astral8"] cd-gpu-map [data-role="find-sensors"]'), null, { timeout: 8000 });
      const card = page.locator('.gpu-card[data-gpu="astral8"]');
      const state = () => page.evaluate(read);
      /** Waits until what `read()` gives passes `ok`. @param {(r: ReturnType<typeof read>) => boolean} ok @param {string} what */
      const until = async (ok, what) => {
        const end = Date.now() + 8000;
        let r = await state();
        while (!ok(r)) {
          if (Date.now() > end) assert.fail(`${what}: ${JSON.stringify(r)}`);
          await page.waitForTimeout(100);
          r = await state();
        }
        return r;
      };

      let r = await state();
      assert.equal(r.board, 'astral-5090');
      assert.equal(r.finder, false, 'closed until asked');
      assert.equal(r.about, GUESSED);
      assert.equal(r.dashed, 0, 'no rings to tell apart while nobody looks for a sensor');
      assert.deepEqual(r.tags, { SU317: '42°', SU310: '41°', SU316: '43°', SU315: '43°', SU314: '43°', SU313: '42°', SU311: '36°', SU312: '44°' }, 'one temperature at each chip');
      assert.deepEqual(r.words, { SU317: 'w7?', SU310: 'w0?', SU316: 'w3?', SU315: 'w1?', SU314: 'w5?', SU313: 'w2?', SU311: 'w6', SU312: 'w4' });
      assert.ok(r.smallest !== null && r.smallest >= 15, `values ${r.smallest} px`);
      assert.deepEqual([r.overlaps, r.ringClashes], [0, 0], 'no temperature over another or over a sensor chip');
      assert.ok(r.room && r.room.chip >= 4 && r.room.tags >= 4, `each temperature beside its chip, never on it, and apart: ${JSON.stringify(r.room)}`);
      assert.deepEqual(r.picks, [], 'the rings are buttons only while finding');

      // Open the finder: the first spot without a word is ringed on the map.
      await card.locator('[data-role="find-sensors"]').click();
      r = await until((x) => x.finder && x.step === 'pick', 'the finder opens');
      assert.equal(r.spot, 'SU317');
      assert.deepEqual(r.focus, ['SU317']);
      assert.equal(r.dashed, 7, 'dashed rings: not found yet; the one to warm solid');
      assert.deepEqual(r.picks, ['SU317*', 'SU310', 'SU316', 'SU315', 'SU314', 'SU313', 'SU311', 'SU312'], 'each ring a button, the one to warm pressed');
      assert.equal(r.beside, false, 'the steps under the board: it is in the live side, a column of its own');
      assert.match(r.steps, /hair dryer on its low setting, from 20–30 cm away, for about 20 seconds\. Never use a heat gun, and never touch the board\./);
      assert.equal(r.count, '0 of 8 placed by you');
      assert.equal(r.wide, 0, 'no page wider than the window');
      assert.equal(r.finderOver, false, 'the finder inside its card');

      // The spot to warm: SU313, at the bottom of the right VRM column, from
      // the list, or on a phone by tapping its ring on the board.
      if (width < 600) await card.locator('button.kit-gmap-pick[data-spot="SU313"]').click();
      else await card.locator('cd-select[data-role="finder-spot"] select').selectOption('SU313');
      r = await until((x) => x.focus[0] === 'SU313' && x.spot === 'SU313', 'SU313 ringed');
      assert.ok(r.picks.includes('SU313*'));
      assert.match(r.steps, /warm only SU313 \(bottom of the right VRM column; ringed on the map\)/);

      // Record, then nothing yet: no word placed.
      await card.locator('[data-role="finder-start"]').click();
      r = await until((x) => x.step === 'watch', 'watching');
      assert.equal(r.state, 'none');
      assert.equal(r.placeOff, true, 'nothing to place before a word rises');
      assert.equal(r.rises.length, 8);

      // The dryer: w5 rises 6.2 °C, w2 beside it a little, the others not at all.
      now[5] += 6.2;
      now[2] += 1.1;
      r = await until((x) => x.state === 'clear', 'a clear rise');
      assert.equal(r.verdict, 'w5 rose most: +6.2 °C. Next, w2: +1.1 °C.');
      assert.match(r.lead, /^w5 \+6\.2 °C Right VRM · \d+\.\d → \d+\.\d °C$/, 'the word that rose most, large');
      assert.equal(r.rises.length, 7, 'the others ranked below it');
      assert.equal(r.rises[0], 'w2 +1.1 °C');
      assert.match(r.target, /^SU313 bottom of the right VRM column$/);
      assert.match(r.time, /^Recorded \d+ s ago\.$/);
      assert.equal(r.place, 'Place w5 at SU313');
      // The board in view while placing: scrolled to the button, the ring warmed is on screen too.
      await card.locator('[data-role="finder-place"]').scrollIntoViewIfNeeded();
      r = await state();
      assert.equal(r.boardInView, true, 'the board and the ring warmed stay in view');

      // A save the service refuses: said, nothing placed.
      refuse = true;
      await card.locator('[data-role="finder-place"]').click();
      r = await until((x) => !!x.error, 'the refusal');
      assert.match(r.error, /^Not saved: /);
      assert.deepEqual(r.placed, {});
      refuse = false;

      // Placed: saved for the card model, and drawn at its spot.
      await card.locator('[data-role="finder-place"]').click();
      r = await until((x) => x.count === '1 of 8 placed by you' && x.placed.w5 === 'SU313', 'w5 placed');
      assert.deepEqual(saved.at(-1), { placed: { w5: 'SU313' } });
      assert.equal(r.step, 'pick', 'back to the spots');
      assert.match(r.note, /^w5 placed at SU313\. Let the board cool/);
      assert.notEqual(r.spot, 'SU313', 'on to a spot without a word');
      assert.deepEqual([r.words.SU313, r.words.SU314], ['w5', 'w2'], 'w5 at its chip, its pair’s other word at the other: no guess left in this pair');
      assert.deepEqual([r.tags.SU313, r.tags.SU314], ['49°', '43°'], 'each chip with its own word’s temperature');
      assert.equal(r.dashed, 6, 'w5’s ring solid, and the next spot’s to warm');
      assert.equal(r.about, `${GUESSED} You placed 1 of 8.`);
      assert.deepEqual([r.overlaps, r.ringClashes], [0, 0]);

      // All eight placed (the other seven found the same way): the owner's map.
      now[5] -= 6.2;
      now[2] -= 1.1;
      placed = { ...ALL };
      r = await until((x) => x.count === '8 of 8 placed by you', 'all placed');
      assert.equal(r.about, 'You placed all eight.');
      assert.deepEqual(r.placed, ALL);
      assert.deepEqual(r.words, Object.fromEntries(Object.entries(ALL).map(([w, spot]) => [spot, w])), 'every word where the owner found it, none a guess');
      assert.equal(r.dashed, 0);
      assert.deepEqual([r.overlaps, r.ringClashes], [0, 0]);

      // Copied as text to share.
      await card.locator('[data-role="finder-copy"]').click();
      await page.waitForFunction(() => typeof (/** @type {any} */ (window).copied) === 'string');
      const copied = /** @type {string} */ (await page.evaluate(() => /** @type {any} */ (window).copied)).split('\n');
      assert.match(copied[0], /ROG Astral RTX 5090 OC \(card model 1043:89E3\)/);
      assert.ok(copied.includes('w5 (Right VRM) = SU313, bottom of the right VRM column'), copied.join('\n'));

      // Forgotten, after asking: back to the order Candela assumes.
      await card.locator('[data-role="finder-forget"]').click();
      await page.locator('dialog[open] button', { hasText: 'Forget my placing' }).click();
      r = await until((x) => x.count === '0 of 8 placed by you', 'forgotten');
      assert.deepEqual(saved.at(-1), { placed: {} });
      assert.equal(r.about, GUESSED);
      assert.equal(r.words.SU317, 'w7?');

      // Closed: no ring left.
      await card.locator('[data-role="finder-close"]').click();
      r = await until((x) => !x.finder, 'closed');
      assert.deepEqual(r.focus, []);
      assert.deepEqual(r.picks, []);

      // The board temperatures' list (Start and diagnostics) says how many the owner placed.
      await page.evaluate(() => { location.hash = '#/performance/astral8/start'; });
      placed = { w5: 'SU313' };
      await until((x) => x.head === 'Board temperatures (Power Detector+; 1 of 8 placed by you, the others by GPU Tweak III’s side)', 'one placed, in the list');
      placed = { ...ALL };
      await until((x) => x.head === 'Board temperatures (Power Detector+; placed by you)', 'all placed, in the list');
      assert.deepEqual(real(problems).filter((p) => !/status of 400/.test(p)), [], 'nothing amiss but the refusal asked for');
      await context.close();
    });
  }
});
