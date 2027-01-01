// The GPU page (#/performance) in a browser, with the whole website: one card at
// a time (each at #/performance/<id>, chosen in the page's head when there are
// several), its live side (what is on the card, the main readings with their
// last minutes, the other readings) beside the tabs, a strip with "Readings" in
// a narrow window, and its thermal map (<cd-gpu-map>) drawn as the board
// from what the card reports and how the service counts its memory chips: an
// RTX 3090 with chips on both sides (Front / Back), an RTX 4090 and an RTX 5090
// with all chips on the front and no memory value, a ROG Astral RTX 5090 with
// Power Detector+'s four spots as GPU Tweak III places them (an older service),
// one with all eight board words on the Astral's own board (its eight sensor
// chips where they are, each with one temperature beside it, nothing on the die
// but NVML's values, GPU Tweak III's sides behind a switch) and
// NVML's clocks and PCIe counters, an RX 7900 XTX with
// its memory, cache dies and voltage regulators, a GPU Candela's table doesn't
// know, an RTX 50 card with a hot spot and nothing else, and one with neither.
// Nothing the card doesn't report shows, and nothing says "Not reported".
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';
import { CARDS, PCIE_CLEAN, gpu } from './gpu-cards.js';

const skip = await skipReason();

/** The tuning module's answers from `candela --demo` (gpu-tune.test.js). */
const TUNE = JSON.parse(readFileSync(new URL('../fixtures/gpu-tune-demo.json', import.meta.url), 'utf8'));

const GPUS = [
  ...Object.values(CARDS),
  // An RTX 50 card that reports a hot spot (a later driver), no memory value, no chips counted.
  gpu('rtx5080', 'NVIDIA GeForce RTX 5080', 'nvidia', { temp_c: 58, hotspot_c: 69.5, vram_temp_c: null, mem_clock_mhz: 15001 }),
  // An RTX 50 card with neither, from an older service: no map at all.
  gpu('rtx5070', 'NVIDIA GeForce RTX 5070', 'nvidia', { temp_c: 52, hotspot_c: null, vram_temp_c: null, mem_clock_mhz: 14001 }),
];
const MAPPED = GPUS.length - 1;

const API = { '/api/gpu': { gpus: GPUS, presets: {}, profile_presets: {}, apply_at_start: false } };

/** What a map shows, read in the page. @param {string} id */
function readMap(id) {
  const text = (/** @type {Element | null | undefined} */ e) => (e?.textContent ?? '').replace(/\s+/g, ' ').trim();
  const card = /** @type {HTMLElement} */ (document.querySelector(`.gpu-card[data-gpu="${id}"]`));
  // No thermal map: no section for it.
  const sec = /** @type {HTMLElement | null} */ (card.querySelector('.gpu-heat'));
  const m = sec?.querySelector('cd-gpu-map');
  const svg = m?.querySelector('svg.kit-gmap-board');
  /** The chips at each side of the package (behind the GPU, its outline). */
  const sides = { top: 0, left: 0, right: 0, bottom: 0 };
  const pkg = m?.querySelector('.kit-gmap-pkg, .kit-gmap-pkg-back');
  const [px, py, pw, ph] = ['x', 'y', 'width', 'height'].map((a) => Number(pkg?.getAttribute(a)));
  for (const c of m?.querySelectorAll('.kit-gmap-chip') ?? []) {
    const [x, y, w, h] = ['x', 'y', 'width', 'height'].map((a) => Number(c.getAttribute(a)));
    if (y + h <= py) sides.top++; else if (y >= py + ph) sides.bottom++; else if (x + w <= px) sides.left++; else if (x >= px + pw) sides.right++;
  }
  const values = [...(svg?.querySelectorAll('.kit-gmap-v') ?? [])];
  return {
    hidden: !sec || sec.hidden,
    label: svg?.getAttribute('aria-label') ?? null,
    side: svg?.getAttribute('data-side') ?? null,
    die: [...(m?.querySelectorAll('.kit-gmap-on-die') ?? [])].map(text).join(' '),
    dieHeat: m?.querySelector('.kit-gmap-die + .kit-gmap-heat')?.getAttribute('data-heat') ?? null,
    chips: m?.querySelectorAll('.kit-gmap-chip').length ?? 0,
    chipHeat: [...new Set([...(m?.querySelectorAll('.kit-gmap-chips .kit-gmap-heat') ?? [])].map((r) => r.getAttribute('data-heat')))],
    sides,
    memory: [...(m?.querySelectorAll('.kit-gmap-mem-value') ?? [])].map((g) => [...g.querySelectorAll('text')].map(text).join(' ')),
    memoryTitle: text(m?.querySelector('.kit-gmap-mem-value title')),
    vrm: [...(m?.querySelectorAll('.kit-gmap-vrm .kit-gmap-line') ?? [])].map(text),
    cache: text(m?.querySelector('.kit-gmap-cache')),
    spots: [...(m?.querySelectorAll('.kit-gmap-spot') ?? [])].map((s) => `${s.getAttribute('data-side')} ${text(s.querySelector('.kit-gmap-v'))}`),
    view: svg?.getAttribute('data-view') ?? null,
    views: !!m?.querySelector('cd-segmented.kit-gmap-views'),
    /** Each board sensor: its word, its text, and where its value sits. */
    sensors: [...(svg?.querySelectorAll('.kit-gmap-sensor') ?? [])].map((g) => {
      const v = g.querySelector('text:last-of-type');
      return { word: Number(g.getAttribute('data-word')), text: [...g.querySelectorAll('text')].map(text).join(' '), x: Number(v?.getAttribute('x')), y: Number(v?.getAttribute('y')) };
    }),
    /** Board sensor boxes that overlap each other or a memory chip, in the drawing's units. */
    clashes: (() => {
      const box = (/** @type {Element} */ r) => ['x', 'y', 'width', 'height'].map((a) => Number(r.getAttribute(a)));
      const boxes = [...(svg?.querySelectorAll('.kit-gmap-sbox') ?? [])].map(box);
      const chips = [...(svg?.querySelectorAll('.kit-gmap-chip') ?? [])].map(box);
      const hit = (/** @type {number[]} */ a, /** @type {number[]} */ b) => a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3];
      let n = 0;
      boxes.forEach((a, i) => { for (const b of [...boxes.slice(i + 1), ...chips]) if (hit(a, b)) n++; });
      return n;
    })(),
    /** The board drawn as it is (its layout's id), or null for the drawing of any card. */
    board: m?.querySelector('figure.kit-gmap')?.getAttribute('data-board') ?? null,
    /** The board's sensor chips: name, centre, and the word placed there. */
    rings: [...(svg?.querySelectorAll('.kit-gmap-chipspot') ?? [])].map((g) => {
      const c = g.querySelector('.kit-gmap-ring');
      return { spot: g.getAttribute('data-spot'), x: Number(c?.getAttribute('cx')), y: Number(c?.getAttribute('cy')), placed: g.getAttribute('data-placed'), focus: g.hasAttribute('data-focus') };
    }),
    /** Each chip on the board drawing: its word, the one temperature beside it, the same behind its colour, and "?" where its place in the pair is a guess. */
    tags: [...(svg?.querySelectorAll('.kit-gmap-chipspot') ?? [])].map((g) => `${g.getAttribute('data-spot')} w${g.getAttribute('data-word')} ${[...g.querySelectorAll('.kit-gmap-tag')].map(text).join('/')} ${g.querySelector('.kit-gmap-heat-dot')?.getAttribute('data-heat')}${g.hasAttribute('data-guess') ? ' ?' : ''}`),
    titles: [...(svg?.querySelectorAll('.kit-gmap-chipspot title') ?? [])].map(text),
    /** The board's sensors in the list under the map: name, temperature, highest. */
    list: [...card.querySelectorAll('.gpu-boardlist li')].map((li) => [...li.querySelectorAll('.gpu-boardlist-name, b, .gpu-boardlist-top')].map(text).join(' ')),
    /** What the map's "?" says. */
    about: String(/** @type {any} */ (m?.querySelector('cd-help'))?.text ?? ''),
    /** How far each chip's temperature is written from its ring, at most (drawing units). */
    tagReach: Math.max(0, ...[...(svg?.querySelectorAll('.kit-gmap-chipspot') ?? [])].map((c) => {
      const r = c.querySelector('.kit-gmap-ring');
      const b = c.querySelector('.kit-gmap-tagback');
      if (!r || !b) return 0;
      const [x, y, w, h] = ['x', 'y', 'width', 'height'].map((a) => Number(b.getAttribute(a)));
      const [cx, cy] = [Number(r.getAttribute('cx')), Number(r.getAttribute('cy'))];
      return Math.hypot(Math.max(x - cx, 0, cx - x - w), Math.max(y - cy, 0, cy - y - h));
    })),
    /** The chips' temperatures over a memory chip or the GPU's package. */
    tagClashes: (() => {
      const box = (/** @type {Element} */ r) => ['x', 'y', 'width', 'height'].map((a) => Number(r.getAttribute(a)));
      const tags = [...(svg?.querySelectorAll('.kit-gmap-tagback') ?? [])].map(box);
      const parts = [...(svg?.querySelectorAll('.kit-gmap-chip, .kit-gmap-pkg') ?? [])].map(box);
      const hit = (/** @type {number[]} */ a, /** @type {number[]} */ b) => a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3];
      return tags.reduce((n, a) => n + parts.filter((b) => hit(a, b)).length, 0);
    })(),
    /** Board sensor boxes (and the chips' temperatures) over a sensor chip's centre. */
    ringClashes: (() => {
      const boxes = [...(svg?.querySelectorAll('.kit-gmap-sbox, .kit-gmap-tagback') ?? [])].map((r) => ['x', 'y', 'width', 'height'].map((a) => Number(r.getAttribute(a))));
      const rings = [...(svg?.querySelectorAll('.kit-gmap-ring') ?? [])].map((c) => [Number(c.getAttribute('cx')), Number(c.getAttribute('cy'))]);
      return boxes.reduce((n, [x, y, w, h]) => n + rings.filter(([cx, cy]) => cx > x && cx < x + w && cy > y && cy < y + h).length, 0);
    })(),
    /** Board sensor boxes (and the chips' temperatures) over each other. */
    overlaps: (() => {
      const boxes = [...(svg?.querySelectorAll('.kit-gmap-sbox, .kit-gmap-tagback') ?? [])].map((r) => ['x', 'y', 'width', 'height'].map((a) => Number(r.getAttribute(a))));
      let n = 0;
      boxes.forEach((a, i) => { for (const b of boxes.slice(i + 1)) if (a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]) n++; });
      return n;
    })(),
    conn: text(m?.querySelector('.kit-gmap-conn text')),
    switch: !!m?.querySelector('cd-segmented'),
    facts: text(m?.querySelector('.kit-gmap-facts')),
    caption: text(m?.querySelector('figcaption')),
    /** The smallest value on screen, in CSS pixels (values the page hides, such as the memory's beside its own reading, aren't on screen). */
    smallest: (() => { const on = values.map((v) => v.getBoundingClientRect().height).filter((x) => x > 0); return on.length ? Math.min(...on) : null; })(),
    width: svg?.getBoundingClientRect().width ?? 0,
  };
}

/**
 * Opens card `id` (#/performance/<id>, or one of its tabs) and waits for it.
 * @param {import('playwright-core').Page} page @param {string} id @param {string} [tab]
 */
async function openCard(page, id, tab = '') {
  await page.evaluate(([x, t]) => { location.hash = `#/performance/${encodeURIComponent(x)}${t ? `/${t}` : ''}`; }, [id, tab]);
  await page.waitForFunction(([x, t]) => !!document.querySelector(`.gpu-card[data-gpu="${x}"]${t ? `[data-tab="${t}"]` : ''}`), [id, tab], { timeout: 8000 });
  await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
}

describe('the GPU page', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(() => h?.close());

  for (const [width, scheme] of /** @type {const} */ ([[1440, 'light'], [390, 'dark']])) {
    test(`${width} px, ${scheme}: short readings and a thermal map of what each card reports`, async () => {
      const { page, problems, context } = await h.page({ width, height: 1000, scheme, api: pretend(API) });
      await liveService(page);
      await page.goto(`${h.url}/#/performance`);
      await shows(page, 'performance');
      // One card at a time, each at its address; in a narrow window the map and
      // the other readings open from the strip's Readings (and stay open).
      await page.waitForSelector('.gpu-card', { timeout: 8000 });
      if (width < 820) await page.locator('.gpu-card [data-role="readings"] button').click();
      /** @type {Record<string, any>} */
      const maps = {};
      /** @type {Record<string, string[]>} */
      const readings = {};
      /** @type {Record<string, string>} */
      const pcie = {};
      /** @type {Record<string, string | boolean>} */
      const board = {};
      let everything = '';
      let inSide = true;
      let pdMap = false;
      const over = [];
      let wider = 0;
      for (const g of GPUS) {
        await openCard(page, g.id);
        if (g.id !== 'rtx5070') {
          await page.waitForFunction((x) => !!document.querySelector(`.gpu-card[data-gpu="${x}"] cd-gpu-map .kit-gmap-board`), g.id, { timeout: 8000 });
        }
        const one = await page.evaluate(([id, read]) => {
          const text = (/** @type {Element | null | undefined} */ e) => (e?.textContent ?? '').replace(/\s+/g, ' ').trim();
          const card = /** @type {HTMLElement} */ (document.querySelector(`.gpu-card[data-gpu="${id}"]`));
          const c = card.getBoundingClientRect();
          // An element's own words, without those of its children.
          const own = (/** @type {Element | null | undefined} */ e) => [...(e?.childNodes ?? [])].filter((n) => n.nodeType === Node.TEXT_NODE).map((n) => n.textContent).join(' ').replace(/\s+/g, ' ').trim();
          return {
            page: document.documentElement.scrollWidth - innerWidth,
            everything: text(document.querySelector('#main')),
            // The map is in the live side, with the readings.
            inSide: !!card.querySelector('.gpu-side .gpu-side-more .gpu-heat'),
            // The readings on the live side, "label: value sub": those with a line (power, clock, the GPU's temperatures), then the others small (the rest on Start and diagnostics).
            readings: [
              ...[...card.querySelectorAll('.gpu-side .gpu-trow')].map((d) => `${own(d.querySelector('.gpu-trow-label'))}: ${text(d.querySelector('.gpu-trow-value'))} ${text(d.querySelector('.gpu-trow-label small'))}`.trim()),
              ...[...card.querySelectorAll('.gpu-others > div')].map((d) => `${own(d.querySelector('dt'))}: ${text(d.querySelector('dd'))} ${text(d.querySelector('dt small'))}`.trim()),
            ],
            // Boxes of the map wider than the card.
            over: [...card.querySelectorAll('.gpu-heat *')].filter((e) => { const b = e.getBoundingClientRect(); return b.width && (b.left < c.left - 0.5 || b.right > c.right + 0.5); }).length,
            pdMap: !!card.querySelector('.gpu-pd cd-gpu-map'),
            map: new Function(`return (${read})`)()(id),
          };
        }, /** @type {const} */ ([g.id, readMap.toString()]));
        // The other readings, the PCIe link's health and the board temperatures: on Start and diagnostics.
        await openCard(page, g.id, 'start');
        const more = await page.evaluate((id) => {
          const text = (/** @type {Element | null | undefined} */ e) => (e?.textContent ?? '').replace(/\s+/g, ' ').trim();
          const card = /** @type {HTMLElement} */ (document.querySelector(`.gpu-card[data-gpu="${id}"]`));
          return {
            page: document.documentElement.scrollWidth - innerWidth,
            everything: text(document.querySelector('#main')),
            readings: [...card.querySelectorAll('.gpu-more .gpu-live > div')]
              .map((d) => `${text(d.querySelector('dt'))}: ${[...(d.querySelector('dd')?.children ?? [])].map(text).filter(Boolean).join(' ')}`),
            pcieOn: text(card.querySelector('.gpu-pcie:not([data-off]) .gpu-pcie-line')),
            pcieOff: text(card.querySelector('.gpu-pcie[data-off]:not([hidden]) .gpu-pcie-line')),
            board: text(card.querySelector('.gpu-board:not([hidden]) .gpu-board-head')),
          };
        }, g.id);
        maps[g.id] = one.map;
        readings[g.id] = [...one.readings, ...more.readings];
        pcie[g.id] = more.pcieOn || more.pcieOff;
        board[g.id] = more.board || false;
        everything += ` ${more.everything}`;
        wider = Math.max(wider, more.page);
        everything += ` ${one.everything}`;
        if (g.id !== 'rtx5070') inSide &&= one.inSide;
        pdMap ||= one.pdMap;
        if (g.id !== 'rtx5070') over.push(one.over);
        wider = Math.max(wider, one.page);
      }
      assert.equal(Object.values(maps).filter((m) => !m.hidden && m.label).length, MAPPED, 'a map on every card that reports one');
      const r = { page: wider, everything, inSide, readings, pcie: { astral8: pcie.astral8, rtx3090: pcie.rtx3090 }, board: { astral8: board.astral8, astral: !!board.astral }, maps, over, pdMap };
      assert.equal(r.page, 0, 'no page wider than the window');
      assert.ok(r.over.every((n) => n === 0), `every map inside its card: ${r.over}`);
      assert.ok(r.inSide, 'the map in the live side of each card');
      for (const phrase of ['Not reported', 'RTX 50 drivers', 'the driver reports', 'as NVIDIA counts']) {
        assert.ok(!r.everything.includes(phrase), `the page doesn't say “${phrase}”`);
      }
      assert.ok(r.readings.astral.includes('Memory clock: 28,002 MHz effective'), r.readings.astral.join(' | '));
      assert.ok(!r.readings.astral.some((x) => x.startsWith('Hot spot')), 'RTX 50 without a hot spot: hidden');
      assert.ok(r.readings.rtx3090.includes('VRAM: 78 °C'), r.readings.rtx3090.join(' | '));
      assert.ok(r.readings.rtx5080.includes('Hot spot: 70 °C'), r.readings.rtx5080.join(' | '));
      assert.ok(!r.readings.rtx5080.some((x) => x.startsWith('VRAM:')), 'no memory value: hidden');
      assert.ok(r.readings.xtx.includes('Memory clock: 2,500 MHz'), 'AMD’s memory clock as it is');

      // Big enough to read: the values at least 16 px tall; the board the live
      // side's width on a wide window, the width of a phone on a phone.
      for (const [id, m] of Object.entries(maps)) {
        if (m.hidden) continue;
        assert.ok(m.smallest >= 16, `${id}: values ${m.smallest} px`);
        if (width > 1000) assert.ok(m.width >= 240 && m.width <= (m.board ? 640 : 460), `${id}: the board is ${m.width} px wide`);
        else assert.ok(m.width >= 280, `${id}: the board is ${m.width} px wide`);
      }

      // RTX 3090: 12 chips on the front, the memory written once, a Front / Back switch.
      const g3 = maps.rtx3090;
      // The hot spot below the die, its name short where the map is narrow.
      assert.match(g3.die, /^GPU 62° hot( spot)? 74°$/);
      assert.equal(g3.chips, 12, 'the front’s twelve');
      assert.deepEqual(g3.sides, { top: 3, left: 4, right: 4, bottom: 1 });
      assert.deepEqual(g3.memory, ['VRAM 78°'], 'one memory value, written once');
      assert.equal(g3.memoryTitle, 'VRAM 78 °C: one value for every chip');
      assert.deepEqual(g3.chipHeat, ['78'], 'every chip in the colour of the one value');
      assert.equal(g3.dieHeat, '62');
      assert.equal(g3.switch, true);
      assert.equal(g3.side, 'front');
      assert.equal(g3.facts, 'Thermal map · 24 × 1 GB GDDR6X · 384-bit · both sides');
      assert.equal(g3.label, 'Thermal map: GPU 62 °C, hot spot 74 °C, VRAM 78 °C, 12 memory chips on each side');

      // RTX 4090: twelve chips, all on the front; no memory value, so none written and no tint.
      const g4 = maps.rtx4090;
      assert.equal(g4.chips, 12);
      assert.equal(g4.switch, false, 'all chips on the front: no switch');
      assert.deepEqual(g4.memory, []);
      assert.deepEqual(g4.chipHeat, [], 'no memory value: plain chips');
      assert.equal(g4.label, 'Thermal map: GPU 58 °C, hot spot 69 °C, 12 memory chips');

      // RTX 5090 on Linux: the GPU's temperature and its sixteen chips.
      const g5 = maps.rtx5090;
      assert.equal(g5.hidden, false, 'the chips are worth a map');
      assert.equal(g5.die, 'GPU 55°');
      assert.deepEqual(g5.sides, { top: 4, left: 5, right: 5, bottom: 2 });
      assert.equal(g5.switch, false);
      assert.equal(g5.facts, 'Thermal map · 16 × 2 GB GDDR7 · 512-bit');

      // ROG Astral: Power Detector+'s four spots at the die's sides, GPU Tweak III's places.
      const a = maps.astral;
      assert.equal(a.die, 'GPU 38°', 'no hot spot on the die');
      assert.deepEqual(a.spots, ['top 40°', 'left 39°', 'right 40°', 'bottom 41°']);
      assert.equal(a.chips, 16);
      assert.deepEqual(a.memory, []);
      assert.equal(a.conn, '583 W');
      assert.equal(a.label, 'Thermal map: GPU 38 °C, top of the board 40 °C, left of the board 39 °C, right of the board 40 °C, bottom of the board 41 °C, 12V-2x6 583 W, 16 memory chips');
      assert.equal(a.view, 'sides', 'an older service: GPU Tweak III’s four sides');
      assert.equal(a.views, false, 'no names: no switch');
      assert.deepEqual(a.sensors, []);
      assert.equal(r.pdMap, false, 'Power Detector+ draws no map of its own');

      // ROG Astral with all eight board words, on its own board (by its PCI
      // subsystem): the eight sensor chips where they are, each with the one
      // word shown there, nothing on the die but NVML's values.
      const a8 = maps.astral8;
      assert.equal(a8.board, 'astral-5090', 'the Astral RTX 5090 drawn as it is');
      assert.equal(a8.view, 'each');
      assert.equal(a8.views, true, 'GPU Tweak III’s sides one click away');
      assert.deepEqual(a8.spots, [], 'no sides while each sensor shows');
      assert.equal(a8.die, 'GPU 40°', 'no board sensor on the die: none is near it');
      // The drawing's board is 591 × 300.5 at (40, 34), the real one's 263 × 134 mm; the chips at their fractions of it.
      const where = { SU317: [0.11, 0.16], SU310: [0.09, 0.91], SU316: [0.33, 0.17], SU315: [0.93, 0.16], SU314: [0.7, 0.12], SU313: [0.71, 0.94], SU311: [0.23, 0.98], SU312: [0.49, 0.86] };
      assert.deepEqual(a8.rings.map((x) => x.spot).sort(), Object.keys(where).sort());
      for (const ring of a8.rings) {
        const [fx, fy] = where[/** @type {keyof typeof where} */ (ring.spot)];
        assert.ok(Math.abs(ring.x - (40 + fx * 591)) < 1 && Math.abs(ring.y - (34 + fy * 300.5)) < 1, `${ring.spot} at ${ring.x}, ${ring.y}`);
        assert.equal(ring.placed, null, 'nothing placed by the owner');
      }
      // One temperature at each chip, its dot in that temperature's colour. That
      // the order in a pair is a guess is in the chip's tooltip, not on the map.
      assert.deepEqual(a8.tags, [
        'SU317 w7 42° 42 ?', 'SU310 w0 41° 41 ?', 'SU316 w3 43° 43 ?', 'SU315 w1 43° 43 ?',
        'SU314 w5 43° 43 ?', 'SU313 w2 42° 42 ?', 'SU311 w6 36° 36', 'SU312 w4 44° 44',
      ]);
      assert.equal(a8.titles[0], 'Left VRM, top 42 °C (SU317, top of the left VRM column, by the bracket) Which of this pair’s two sensors sits here is a guess.');
      assert.equal(a8.titles[6], 'Bottom edge 36 °C (SU311, bottom edge, above the left of the PCI Express fingers)');
      assert.match(a8.about, /come in pairs, and which of the two is which is mostly a guess\. “Find which sensor is which” settles it\./);
      assert.deepEqual(a8.list, [
        'Left VRM, top 42 °C Highest 42°', 'Left VRM, bottom 41 °C Highest 41°', 'Right VRM, top 43 °C Highest 43°', 'Right VRM, bottom 42 °C Highest 42°',
        'Beside the power plug 43 °C Highest 43°', 'Above the memory 43 °C Highest 43°', 'Below the memory 44 °C Highest 44°', 'Bottom edge 36 °C Highest 36°',
      ], 'the same numbers in the list under the map');
      assert.ok(a8.tagReach < 30, `each temperature right beside its chip (${a8.tagReach})`);
      assert.equal(a8.overlaps, 0, 'no temperature over another');
      assert.equal(a8.ringClashes, 0, 'no temperature over a sensor chip');
      assert.equal(a8.tagClashes, 0, 'none over a memory chip or the GPU');
      assert.doesNotMatch(a8.caption, /Thermal map ·|Dashed:/);
      assert.match(a8.facts, /ROG Astral RTX 5090 \(board CG14530BS\)/);
      assert.match(a8.label, /Left VRM, top 42 °C, Left VRM, bottom 41 °C, Right VRM, top 43 °C, Right VRM, bottom 42 °C, Beside the power plug 43 °C/);
      assert.ok(!/–|assumed| or /.test(a8.label), 'no range and no pair for a screen reader either');
      assert.ok(!/top of the board/.test(a8.label), 'each sensor, not the sides');
      // In the readings: every word by name and number, NVML's clocks and the power limit.
      const r8 = r.readings.astral8;
      for (const want of ['Left VRM · w0: 41 °C', 'Top · w1: 43 °C', 'Bottom · w4: 44 °C', 'Not on GPU Tweak III\'s map · w6: 36 °C', 'SM clock: 1,050 MHz', 'Video clock: 1,455 MHz', 'Power: 67.4 W of 600 W', 'Memory controller: 13 %']) {
        assert.ok(r8.includes(want), `${want} in ${r8.join(' | ')}`);
      }
      assert.ok(!r8.some((x) => /^(Core|VRM \d|Memory \d|Spot \d):/.test(x)), 'no old names');
      assert.ok(!r8.some((x) => x.startsWith('Module power') || x.startsWith('Memory power')), 'GeForce: no scoped power, hidden');
      assert.equal(r.board.astral8, 'Board temperatures (Power Detector+; named by GPU Tweak III’s side, places not confirmed)');
      assert.equal(r.board.astral, false, 'an older service: no list of words');
      // PCIe link health: all zero but the link's retraining, so one quiet line.
      assert.equal(r.pcie.astral8, 'No errors since the driver loaded. The link retrained 9 times, normal when it changes speed to save power.');
      assert.equal(r.pcie.rtx3090, 'This card’s driver doesn’t count PCIe errors.', 'no counters: greyed out, in its place');

      // RX 7900 XTX: memory, cache dies and voltage regulators where they are.
      const x = maps.xtx;
      assert.match(x.die, /^GPU 63° hot( spot)? 86°$/);
      assert.deepEqual(x.memory, ['VRAM 74°']);
      assert.equal(x.cache, 'Cache dies 71 °C');
      assert.deepEqual(x.vrm, ['Core 68°', 'Mem 64°'], 'the SoC’s isn’t reported: not drawn');
      assert.deepEqual(x.list, ['Core VRM 68 °C Highest 68°', 'Memory VRM 64 °C Highest 64°', 'Cache dies 71 °C Highest 71°'], 'the parts it reports in the list too');
      assert.deepEqual(x.sides, { top: 4, left: 0, right: 4, bottom: 4 });
      assert.equal(x.switch, false);
      assert.deepEqual(x.spots, []);
      assert.equal(x.conn, '');

      // A GPU the table doesn't know: its six positions spread around the die.
      const u = maps.unknown;
      assert.deepEqual(u.sides, { top: 1, left: 2, right: 2, bottom: 1 });
      assert.equal(u.facts, 'Thermal map · 6 × 2 GB · 192-bit');

      // A hot spot and nothing else: the die, no chips.
      const b = maps.rtx5080;
      assert.match(b.die, /^GPU 58° hot( spot)? 70°$/);
      assert.equal(b.chips, 0, 'no memory value and no count: no chips');
      assert.equal(b.label, 'Thermal map: GPU 58 °C, hot spot 70 °C');
      // Neither: nothing more than the temperature, so no map.
      assert.equal(maps.rtx5070.hidden, true);

      // The RTX 3090's back: the other twelve, mirrored, the memory value again, no die value.
      await openCard(page, 'rtx3090');
      await page.locator('.gpu-card[data-gpu="rtx3090"] cd-segmented label').nth(1).click();
      await page.waitForFunction(() => document.querySelector('.gpu-card[data-gpu="rtx3090"] svg.kit-gmap-board')?.getAttribute('data-side') === 'back');
      const back = await page.evaluate(([read]) => new Function(`return (${read})`)()('rtx3090'), [readMap.toString()]);
      assert.equal(back.chips, 12);
      assert.deepEqual(back.sides, { top: 3, left: 4, right: 4, bottom: 1 });
      assert.deepEqual(back.memory, ['VRAM 78°']);
      assert.equal(back.die, '', 'the GPU is on the other side');
      assert.match(back.label, /^Thermal map: Back, /);
      assert.match(back.facts, /^The back, as seen from behind/);

      // The Astral's switch to GPU Tweak III's four sides, made from the words.
      await openCard(page, 'astral8');
      await page.locator('.gpu-card[data-gpu="astral8"] cd-segmented.kit-gmap-views label').nth(1).click();
      await page.waitForFunction(() => document.querySelector('.gpu-card[data-gpu="astral8"] svg.kit-gmap-board')?.getAttribute('data-view') === 'sides');
      const tweak = await page.evaluate(([read]) => new Function(`return (${read})`)()('astral8'), [readMap.toString()]);
      assert.deepEqual(tweak.spots, ['top 43°', 'left 41°', 'right 43°', 'bottom 44°']);
      assert.deepEqual(tweak.sensors, []);
      assert.equal(tweak.die, 'GPU 40°', 'the core sensor counts to the top side');
      assert.match(tweak.label, /top of the board 43 °C/);
      assert.deepEqual(real(problems), []);
      await context.close();
    });
  }

  test('the temperatures apart: the memory’s sensors as one colour and a list, why a temperature is missing, a WireView’s pins', async () => {
    const vram = { ...CARDS.astral8, id: 'vram', live: { ...CARDS.astral8.live, hotspot_c: 78, vram_temp_c: 62, vram_sensors: [56, 58, 62, 60, 59, 57, 61, 58].map((c, id) => ({ id, c })) } };
    const note = { ...CARDS.astral8, id: 'note', live: { ...CARDS.astral8.live, vram_sensors: null, temps_note: { code: 'pawnio_missing', message: 'PawnIO isn’t installed.' } } };
    const wired = { ...CARDS.rtx4090, id: 'wired', part: 'gpu:pci-1' };
    const pins = [7.1, 7.4, 7.2, 7.9, 7.3, 7.5].map((value, i) => ({ id: `wireview/x/pin${i + 1}_current`, name: `Pin ${i + 1} current`, kind: 'current', unit: 'A', value, hardware: 'WireView Pro II', part: { source: 'WireView', key: 'gpu:pci-1' } }));
    const { page, problems, context } = await h.page({ width: 1440, height: 1000, api: pretend({ '/api/gpu': { gpus: [vram, note, wired], presets: {}, profile_presets: {}, apply_at_start: false }, '/api/sensors': { readings: pins } }) });
    await liveService(page);
    await page.goto(`${h.url}/#/performance`);
    await shows(page, 'performance');
    await openCard(page, 'vram');
    await page.waitForSelector('.gpu-card[data-gpu="vram"] .kit-gmap-mem-value', { timeout: 8000 });
    const look = (/** @type {string} */ id) => page.evaluate((x) => {
      const text = (/** @type {Element | null | undefined} */ e) => (e?.textContent ?? '').replace(/\s+/g, ' ').trim();
      const c = document.querySelector(`.gpu-card[data-gpu="${x}"]`);
      const chips = [...(c?.querySelectorAll('.kit-gmap-chips .kit-gmap-heat') ?? [])];
      return {
        label: c?.querySelector('svg.kit-gmap-board')?.getAttribute('aria-label') ?? '',
        over: (() => {
          const box = (/** @type {Element} */ r) => ['x', 'y', 'width', 'height'].map((a) => Number(r.getAttribute(a)));
          const plate = c?.querySelector('.kit-gmap-mem-value .kit-gmap-plate');
          if (!plate) return -1;
          const [px, py, pw, ph] = box(plate);
          return [...(c?.querySelectorAll('.kit-gmap-chip, .kit-gmap-pkg, .kit-gmap-tagback') ?? [])].map(box).filter(([x, y, w, h]) => x < px + pw && px < x + w && y < py + ph && py < y + h).length;
        })(),
        value: text(c?.querySelector('.kit-gmap-mem-value')), chips: chips.length, heats: [...new Set(chips.map((e) => getComputedStyle(e).fill))].length,
        row: text(c?.querySelector('.gpu-trow[data-k="vram"] .gpu-trow-label')), each: c?.querySelector('.gpu-trow[data-k="vram"]')?.getAttribute('title') ?? null,
        order: [...(c?.querySelectorAll('.gpu-heats .gpu-trow') ?? [])].map((e) => e.getAttribute('data-k')),
        note: text(c?.querySelector('[data-role="temps-note"]')), noteTitle: c?.querySelector('[data-role="temps-note"]')?.getAttribute('title') ?? null,
        link: c?.querySelector('[data-role="temps-note"] a')?.getAttribute('href') ?? null,
        pins: [...(c?.querySelectorAll('.gpu-plug [role="meter"]') ?? [])].map((m) => m.getAttribute('aria-valuetext')), plug: c?.querySelector('.gpu-plug')?.getAttribute('title') ?? null,
      };
    }, id);
    const a = await look('vram');
    assert.match(a.value, /VRAM 62°$/);
    assert.equal(a.over, 0, 'over no chip, no board temperature and not the GPU');
    assert.match(a.value, /the hottest of 8 sensors, 56 to 62 °C\. Which chip each sits in isn’t known\./);
    assert.match(a.label, /VRAM 62 °C \(8 sensors, 56 to 62 °C\)/);
    assert.deepEqual([a.chips, a.heats], [16, 1], 'every chip in one colour: nobody claims to know a chip’s own');
    assert.equal(a.row, 'VRAM 8 sensors, 56–62 °C');
    assert.equal(a.each, '0: 56 °C · 1: 58 °C · 2: 62 °C · 3: 60 °C · 4: 59 °C · 5: 57 °C · 6: 61 °C · 7: 58 °C');
    assert.deepEqual(a.order, ['temp', 'hotspot', 'vram']);
    assert.equal(a.note, '', 'nothing missing: no note');
    assert.equal(a.plug, 'Current per pin, from Power Detector+');
    // Neither can be read: plain chips, no number, and why in a few words.
    await openCard(page, 'note');
    const n = await look('note');
    assert.deepEqual([n.chips, n.value, n.order], [0, '', ['temp']]);
    assert.equal(n.note, 'Hot spot and VRAMneeds PawnIO · Settings');
    assert.equal(n.noteTitle, 'PawnIO isn’t installed.');
    assert.equal(n.link, '#/settings/pc/dependencies');
    // A card without pins of its own, a WireView at its plug.
    await openCard(page, 'wired');
    await page.waitForSelector('.gpu-card[data-gpu="wired"] .gpu-plug', { timeout: 8000 });
    const w = await look('wired');
    assert.deepEqual(w.pins, ['7.1 A', '7.4 A', '7.2 A', '7.9 A', '7.3 A', '7.5 A']);
    assert.equal(w.plug, 'Current per pin, from WireView Pro II');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('PCIe link health: quiet at zero, a warning when errors rise, greyed out without counters', async () => {
    let polls = 0;
    const counts = (/** @type {number} */ bad) => PCIE_CLEAN.map((c) => ({ id: c.id, count: c.id === 'bad_tlp' ? bad : c.id === 'nak_sent' ? bad * 2 : c.count }));
    const answer = () => {
      polls++;
      // Clean for the first two reads, then bad TLPs rise.
      const bad = polls <= 2 ? 0 : (polls - 2) * 3;
      return {
        gpus: [
          gpu('riser', 'NVIDIA GeForce RTX 5090', 'nvidia', { pcie_errors: counts(bad) }),
          gpu('steady', 'NVIDIA GeForce RTX 3090', 'nvidia', { pcie_errors: counts(0).map((c) => (c.id === 'receiver' ? { ...c, count: 4092 } : c)) }),
          gpu('none', 'AMD Radeon RX 7900 XTX', 'amd', {}),
        ],
        presets: {}, profile_presets: {}, apply_at_start: false,
      };
    };
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api: pretend({ '/api/gpu': answer }) });
    await liveService(page);
    await page.goto(`${h.url}/#/performance`);
    await shows(page, 'performance');
    // One card shows at a time; each card's link health counts from when the page opened.
    const read = async (/** @type {string} */ id) => {
      await openCard(page, id, 'start');
      return page.evaluate((x) => {
        const s = /** @type {HTMLElement | null} */ (document.querySelector(`.gpu-card[data-gpu="${x}"] .gpu-pcie`));
        const text = (s?.querySelector('.gpu-pcie-line')?.textContent ?? '').replace(/\s+/g, ' ').trim();
        const list = [...(s?.querySelectorAll('.gpu-pcie-list > div') ?? [])].map((d) => [...d.children].map((c) => c.textContent?.trim()).join(' '));
        return { hidden: !s || s.hidden, off: !!s && 'off' in s.dataset, state: s?.dataset.state ?? null, tone: s?.dataset.tone ?? null, text, list, rose: [...(s?.querySelectorAll('[data-rose]') ?? [])].map((d) => d.getAttribute('data-counter')) };
      }, id);
    };
    await openCard(page, 'riser', 'start');
    await page.waitForFunction(() => document.querySelector('.gpu-card[data-gpu="riser"] .gpu-pcie')?.getAttribute('data-state') === 'clean', null, { timeout: 8000 });
    const first = { riser: await read('riser'), steady: await read('steady'), none: await read('none') };
    assert.equal(first.riser.text, 'No errors since the driver loaded. The link retrained 9 times, normal when it changes speed to save power.');
    assert.equal(first.riser.tone, null);
    assert.equal(first.steady.state, 'steady');
    assert.equal(first.steady.text, '4,092 errors counted since the driver loaded, none since this page opened. The link retrained 9 times, normal when it changes speed to save power.');
    assert.deepEqual(first.steady.list, ['Receiver errors 4,092']);
    assert.deepEqual(first.riser.list, [], 'all zero: no list');
    assert.equal(first.none.hidden, false, 'AMD: no counters, the section stays');
    assert.equal(first.none.off, true, 'greyed out');
    assert.equal(first.none.text, 'This card’s driver doesn’t count PCIe errors.');
    assert.equal(first.riser.off, false);
    await openCard(page, 'riser', 'start');
    await page.waitForFunction(() => document.querySelector('.gpu-card[data-gpu="riser"] .gpu-pcie')?.getAttribute('data-state') === 'rising', null, { timeout: 8000 });
    const later = { riser: await read('riser'), steady: await read('steady') };
    assert.equal(later.riser.tone, 'warn');
    assert.match(later.riser.text, /^Errors are rising: \+\d+ bad TLPs, \+\d+ NAKs sent since this page opened\. Reseat the card/);
    assert.deepEqual(later.riser.rose, ['bad_tlp', 'nak_sent']);
    assert.equal(later.steady.state, 'steady', 'counts that stay where they were don’t warn');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('every card has the same sections in the same order; two of one model are numbered', async () => {
    const amd = gpu('amd', 'AMD Radeon RX 7900 XTX', 'amd', {}, {
      voltage: { supported: true, writable: true, step: 1, changed: false, field: 'voltage_mv', unit: 'mV', current: 1100, default: 1100, min: 700, max: 1150 },
    });
    const cards = [
      gpu('a', 'NVIDIA GeForce RTX 3090', 'nvidia', { pcie_errors: PCIE_CLEAN }),
      gpu('b', 'NVIDIA GeForce RTX 3090', 'nvidia', { pcie_errors: PCIE_CLEAN }),
      { ...CARDS.astral8, card_modes: [{ id: 'oc', name: 'OC mode', values: { core_offset_mhz: 60 } }] },
      amd,
    ];
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api: pretend({ '/api/gpu': { gpus: cards, presets: {}, profile_presets: {}, apply_at_start: false } }) });
    await liveService(page);
    await page.goto(`${h.url}/#/performance`);
    await shows(page, 'performance');
    await page.waitForSelector('[data-role="chooser"]', { timeout: 8000 });
    /** Each tab's shown sections in page order, greyed out ones marked "-", and the live side's. */
    const r = [];
    for (const id of cards.map((c) => c.id)) {
      /** @type {Record<string, string[]>} */
      const secs = {};
      let name = '';
      let caps = false;
      /** @type {string[]} */
      let side = [];
      for (const tab of ['manual', 'presets', 'start']) {
        await openCard(page, id, tab);
        const one = await page.evaluate((x) => {
          const c = /** @type {HTMLElement} */ (document.querySelector(`.gpu-card[data-gpu="${x}"]`));
          const shown = (/** @type {string} */ sel) => [...c.querySelectorAll(sel)].filter((e) => !/** @type {HTMLElement} */ (e).hidden)
            .map((e) => `${/** @type {HTMLElement} */ (e).dataset.sec}${'off' in /** @type {HTMLElement} */ (e).dataset ? '-' : ''}`);
          return {
            name: c.querySelector('h2')?.textContent ?? '',
            secs: shown('.gpu-panel [data-sec]'),
            side: shown('.gpu-side [data-sec]'),
            caps: [...c.querySelectorAll('.gpu-group-head h3, .gpu-block-head h3')].some((h) => getComputedStyle(h).textTransform === 'uppercase'),
            tabs: [...c.querySelectorAll('cd-tabs a')].map((a) => a.textContent?.replace(/\s+/g, ' ').trim()),
          };
        }, id);
        secs[tab] = one.secs;
        name = one.name;
        side = one.side;
        caps ||= one.caps;
        assert.deepEqual(one.tabs, ['Tune automatically', 'Set by hand', 'Presets', 'Benchmark', 'Diagnostics']);
      }
      r.push({ name, secs, caps, side });
    }
    const shared = {
      manual: ['actions', 'power', 'clocks', 'voltage', 'cooling', 'frame-rate'],
      presets: ['presets'],
      start: ['start', 'notes', 'crashes', 'more', 'pcie'],
    };
    for (const c of r) {
      for (const [tab, want] of Object.entries(shared)) {
        assert.deepEqual(c.secs[tab].map((x) => x.replace(/-$/, '')).filter((x) => want.includes(x)), want, `${c.name}, ${tab}: ${c.secs[tab].join(' ')}`);
      }
      // The live side: the name, what is on the card, the readings with their lines, the thermal map.
      assert.deepEqual(c.side.filter((x) => ['head', 'applied', 'readings'].includes(x)), ['head', 'applied', 'readings'], `${c.name}: ${c.side.join(' ')}`);
      assert.equal(c.caps, false, `${c.name}: headings in the kit's case`);
    }
    const names = ['NVIDIA GeForce RTX 3090 #1', 'NVIDIA GeForce RTX 3090 #2', CARDS.astral8.name, 'AMD Radeon RX 7900 XTX'];
    assert.deepEqual(r.map((c) => c.name), names);
    // NVIDIA: Voltage greyed out with the reason; AMD: no PCIe counters, greyed out.
    assert.ok(r[0].secs.manual.includes('voltage-'), r[0].secs.manual.join(' '));
    assert.ok(r[3].secs.start.includes('pcie-') && r[3].secs.manual.includes('voltage'), `${r[3].secs.start.join(' ')} / ${r[3].secs.manual.join(' ')}`);
    // What only some cards have comes last on its tab: Power Detector+ on Start and diagnostics, the card maker's modes under the presets.
    assert.deepEqual(r[2].secs.start.slice(r[2].secs.start.indexOf('pcie') + 1), ['power-detector']);
    assert.deepEqual(r[2].secs.presets.slice(r[2].secs.presets.indexOf('presets') + 1), ['modes']);
    assert.deepEqual(r[0].secs.start.slice(r[0].secs.start.indexOf('pcie') + 1), []);
    assert.deepEqual(r[0].secs.presets.slice(r[0].secs.presets.indexOf('presets') + 1), []);
    // The chooser names the models, numbered when two are the same.
    await page.locator('[data-role="chooser"]').click();
    const listed = await page.locator('.kit-menu-item').evaluateAll((l) => l.map((e) => e.querySelector('.kit-menu-text > span')?.textContent));
    assert.deepEqual(listed, names.map((n) => n.replace(/^(?:NVIDIA GeForce|AMD Radeon) /, '')), 'the chooser names the models');
    await page.keyboard.press('Escape');
    // The address names the tab; the card's own address has the page's title.
    await openCard(page, 'a', 'start');
    assert.equal(await page.title(), 'Diagnostics – Performance – Candela');
    await openCard(page, 'a');
    assert.equal(await page.title(), 'Performance – Candela');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('two cards of one model: each says where it sits (its slot, else its PCI address) in the chooser and its title; its facts list both', async () => {
    const cards = [
      gpu('a', 'NVIDIA GeForce RTX 3090', 'nvidia', { pcie_errors: PCIE_CLEAN }, { pci: { address: '01:00.0' }, slot: 'PCIEX16_1', place: 'PCIEX16_1', part: 'gpu:pci-1-0-0' }),
      gpu('b', 'NVIDIA GeForce RTX 3090', 'nvidia', { pcie_errors: PCIE_CLEAN }, { pci: { address: '02:00.0' }, place: '02:00.0', part: 'gpu:pci-2-0-0' }),
    ];
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api: pretend({ '/api/gpu': { gpus: cards, presets: {}, profile_presets: {}, apply_at_start: false } }) });
    await liveService(page);
    await page.goto(`${h.url}/#/performance/a`);
    await shows(page, 'performance');
    await page.waitForSelector('[data-role="chooser"]', { timeout: 8000 });
    const head = await page.evaluate(() => ({
      chooser: document.querySelector('[data-role="chooser"]')?.getAttribute('aria-label'),
      shown: document.querySelector('.gpu-chooser-name')?.textContent?.replace(/\s+/g, ' ').trim(),
      title: document.querySelector('.gpu-card h2.gpu-name')?.textContent?.replace(/\s+/g, ' ').trim(),
    }));
    assert.equal(head.chooser, 'Graphics card: NVIDIA GeForce RTX 3090 · PCIEX16_1, NVIDIA · Stock. Choose another');
    assert.equal(head.shown, 'RTX 3090 · PCIEX16_1');
    assert.equal(head.title, 'NVIDIA GeForce RTX 3090 · PCIEX16_1', 'not numbered: the place tells them apart');
    await page.locator('[data-role="chooser"]').click();
    const items = await page.locator('.kit-menu-item').evaluateAll((l) => l.map((e) => [e.querySelector('.kit-menu-text > span')?.textContent, e.querySelector('.kit-menu-detail')?.textContent ?? '']));
    assert.deepEqual(items.map(([n]) => n), ['RTX 3090', 'RTX 3090']);
    assert.match(String(items[0][1]), /^PCIEX16_1 · NVIDIA · Stock/);
    assert.match(String(items[1][1]), /^02:00\.0 · NVIDIA · Stock/);
    await page.keyboard.press('Escape');
    await openCard(page, 'b', 'start');
    const facts = await page.evaluate(() => Object.fromEntries([...document.querySelectorAll('.gpu-card[data-gpu="b"] .gpu-facts > div')]
      .map((d) => [d.querySelector('dt')?.textContent, d.querySelector('dd')?.textContent])));
    assert.equal(facts['PCI address'], '02:00.0');
    assert.equal(facts.Slot, undefined, 'no slot known: the address alone');
    await openCard(page, 'a', 'start');
    const a = await page.evaluate(() => Object.fromEntries([...document.querySelectorAll('.gpu-card[data-gpu="a"] .gpu-facts > div')]
      .map((d) => [d.querySelector('dt')?.textContent, d.querySelector('dd')?.textContent])));
    assert.deepEqual([a.Slot, a['PCI address']], ['PCIEX16_1', '01:00.0']);
    // On a small phone the name and its place shrink: the caret stays inside the button.
    await page.setViewportSize({ width: 320, height: 640 });
    await until(page, () => {
      const b = document.querySelector('[data-role="chooser"]')?.getBoundingClientRect();
      const c = document.querySelector('[data-role="chooser"] .gpu-chooser-caret')?.getBoundingClientRect();
      return !!b && !!c && b.width > 0 && c.right <= b.right && c.left >= b.left;
    });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the back of a board with more chips on one side is its mirror', async () => {
    const lopsided = gpu('lop', 'NVIDIA Example Workstation GPU', 'nvidia', { temp_c: 50, vram_temp_c: 60 }, {
      memory: { bus_width_bits: 256, per_side: 8, chips: 16, chip_gb: 2, clamshell: true, front: { top: 2, left: 4, right: 1, bottom: 1 }, front_from: 'table' },
    });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api: pretend({ '/api/gpu': { gpus: [lopsided], presets: {}, profile_presets: {}, apply_at_start: false } }) });
    await liveService(page);
    await page.goto(`${h.url}/#/performance`);
    await shows(page, 'performance');
    await page.waitForSelector('.gpu-card[data-gpu="lop"] svg.kit-gmap-board');
    const read = readMap.toString();
    const front = await page.evaluate(([fn]) => new Function(`return (${fn})`)()('lop'), [read]);
    assert.deepEqual(front.sides, { top: 2, left: 4, right: 1, bottom: 1 });
    await page.locator('.gpu-card[data-gpu="lop"] cd-segmented label').nth(1).click();
    await page.waitForFunction(() => document.querySelector('.gpu-card[data-gpu="lop"] svg.kit-gmap-board')?.getAttribute('data-side') === 'back');
    const back = await page.evaluate(([fn]) => new Function(`return (${fn})`)()('lop'), [read]);
    assert.deepEqual(back.sides, { top: 2, left: 1, right: 4, bottom: 1 }, 'left and right change places');
    assert.deepEqual(real(problems), []);
    await context.close();
  });
  test('several cards: chosen in the page’s head, an address each, changes kept per card and listed beside, a raise asked, kept or gone back', async () => {
    const cards = [
      gpu('a', 'NVIDIA GeForce RTX 3090', 'nvidia', { pcie_errors: PCIE_CLEAN }),
      gpu('b', 'NVIDIA GeForce RTX 3090', 'nvidia', { pcie_errors: PCIE_CLEAN }),
      gpu('amd', 'AMD Radeon RX 7900 XTX', 'amd', {}),
    ];
    /** @type {any[]} */
    const puts = [];
    const done = { kept: 0, reverted: 0 };
    const raised = { ...cards[1], power_limit: { ...cards[1].power_limit, current: 380, changed: true } };
    const saved = { ...cards[1], power_limit: { ...cards[1].power_limit, current: 380, changed: true, saved: 380 } };
    // What the service has: card b as it is, and a change on trial.
    const svc = { b: cards[1], trial: false };
    const readings = () => ({ gpus: [cards[0], svc.b, cards[2]], presets: {}, profile_presets: {}, apply_at_start: false, trials: svc.trial ? { b: { seconds_left: 15 } } : {} });
    const api = pretend({
      '/api/gpu': readings,
      'PUT /api/gpu/b': (/** @type {any} */ req) => {
        puts.push(req.body);
        Object.assign(svc, { b: raised, trial: true });
        return { gpu: raised, results: [{ setting: 'power_limit', field: 'power_limit_w', ok: true, written: true, requested: 380, applied: 380 }], trial: { seconds_left: 15 } };
      },
      'POST /api/gpu/b/keep': () => {
        done.kept++;
        Object.assign(svc, { b: saved, trial: false });
        return readings();
      },
      'POST /api/gpu/b/revert': () => {
        done.reverted++;
        Object.assign(svc, { b: cards[1], trial: false });
        return { gpu: cards[1], results: [{ setting: 'power_limit', field: 'power_limit_w', ok: true, written: true, requested: 360, applied: 360 }] };
      },
    });
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/performance`);
    await shows(page, 'performance');
    // #/performance opens the first card; without the tuning module, on Set by hand.
    await page.waitForFunction(() => location.hash === '#/performance/a' && !!document.querySelector('.gpu-card[data-gpu="a"]'), null, { timeout: 8000 });
    const state = () => page.evaluate(() => {
      const text = (/** @type {Element | null | undefined} */ e) => (e?.textContent ?? '').replace(/\s+/g, ' ').trim();
      const btn = document.querySelector('[data-role="chooser"]');
      return {
        hash: location.hash,
        cards: document.querySelectorAll('.gpu-card').length,
        chooser: btn?.getAttribute('aria-label') ?? null,
        pending: document.querySelector('.gpu-pending')?.textContent ?? null,
        side: [...document.querySelectorAll('[data-role="side-pending"] li')].map((li) => /** @type {HTMLElement} */ (li).innerText.replace(/\s+/g, ' ').trim()),
        raise: document.querySelectorAll('[data-role="side-pending"] [data-role="raise"]').length,
        sticky: document.querySelector('.gpu-bar') ? getComputedStyle(/** @type {Element} */ (document.querySelector('.gpu-bar'))).position : null,
        tab: document.querySelector('.gpu-card')?.getAttribute('data-tab') ?? null,
        chosen: text(document.querySelector('.gpu-tabs [aria-selected="true"]')),
        state: text(document.querySelector('[data-role="card-state"]')),
      };
    });
    let s = await state();
    assert.equal(s.cards, 1, 'one card on show');
    assert.equal(s.chooser, 'Graphics card: NVIDIA GeForce RTX 3090 #1, NVIDIA · Stock. Choose another');
    assert.equal(s.tab, 'manual', 'no tuning module: the card opens on Set by hand');
    assert.equal(s.state, 'Stock');
    assert.equal(s.sticky, 'sticky', 'Revert, Reset and Apply stay in view as the tab scrolls');

    // The chooser: every card with its state and readings, the one on show checked; a card leads to the same tab.
    await page.locator('[data-role="chooser"]').click();
    const items = await page.locator('.kit-menu-item').evaluateAll((l) => l.map((e) => ({
      name: e.querySelector('.kit-menu-text > span')?.textContent, detail: e.querySelector('.kit-menu-detail')?.textContent ?? '',
      checked: e.getAttribute('aria-checked'), href: e.getAttribute('href'), role: e.getAttribute('role'),
    })));
    assert.deepEqual(items.map((i) => [i.name, i.checked, i.href, i.role]), [
      ['RTX 3090 #1', 'true', '#/performance/a', 'menuitemradio'],
      ['RTX 3090 #2', 'false', '#/performance/b', 'menuitemradio'],
      ['RX 7900 XTX', 'false', '#/performance/amd', 'menuitemradio'],
    ]);
    assert.match(items[1].detail, /^NVIDIA · Stock · \d+ °C · \d+ W$/, items[1].detail);
    await page.keyboard.press('Escape');
    await page.locator('.gpu-tabs a', { hasText: 'Presets' }).click();
    await page.waitForFunction(() => location.hash === '#/performance/a/presets');
    await page.locator('[data-role="chooser"]').click();
    await page.locator('.kit-menu-item', { hasText: 'RTX 3090 #2' }).click();
    await page.waitForFunction(() => location.hash === '#/performance/b/presets' && document.querySelector('.gpu-card')?.getAttribute('data-gpu') === 'b');

    // A change waits on its card: counted on the tab, in the chooser, and listed on the live side, a raise marked.
    await openCard(page, 'b', 'manual');
    const slide = (/** @type {number} */ v) => page.evaluate((x) => {
      const el = /** @type {any} */ (document.querySelector('.gpu-set[data-key="power_limit"] cd-slider'));
      el.value = x;
      el.dispatchEvent(new Event('input', { bubbles: true }));
    }, v);
    await slide(380);
    await page.waitForFunction(() => document.querySelector('.gpu-pending')?.textContent === '1 change not applied');
    s = await state();
    assert.deepEqual(s.side, ['Power limit 360 W → 380 W raise'], 'Apply would change, from and to');
    assert.equal(s.raise, 1);
    assert.match(s.chooser ?? '', /1 change not applied/, 'the chooser says which card has changes');
    assert.match(await page.locator('.gpu-tabs a', { hasText: 'Set by hand' }).innerText(), /^Set by hand\s*1$/, 'the tab counts them');
    // The slider's line: now, what Apply sets and how far from stock, each once.
    assert.equal(await page.locator('.gpu-set[data-key="power_limit"] cd-slider').getAttribute('status'), 'Now 360 W, stock · Apply sets 380 W: +20 W (+6 %)');
    // Another card has none; back on this one, on another tab, the change is still listed beside it.
    await openCard(page, 'a', 'manual');
    assert.equal((await state()).pending, '');
    await openCard(page, 'b', 'start');
    s = await state();
    assert.deepEqual(s.side, ['Power limit 360 W → 380 W raise']);
    assert.equal(await page.locator('[data-role="side-pending"] a').getAttribute('href'), '#/performance/b/manual', 'a way to Set by hand');
    await openCard(page, 'b', 'manual');
    // Revert drops it.
    await page.locator('[data-role="revert"] button').click();
    await page.waitForFunction(() => document.querySelector('.gpu-pending')?.textContent === '' && !document.querySelector('[data-role="side-pending"]'));

    // Apply asks before a raise, then the change is on trial: Keep saves it.
    await slide(380);
    await page.evaluate(() => localStorage.removeItem('candela.gpu.warned.power'));
    await page.locator('[data-role="apply"] button').click();
    const raise = page.locator('dialog[open]');
    await raise.waitFor();
    assert.match(await raise.innerText(), /Raise the power limit\?[\s\S]*Power limit: 360 W → 380 W/);
    await raise.locator('.dlg-foot button', { hasText: 'Apply to' }).click();
    await page.waitForFunction(() => /Keep these values\?/.test(document.querySelector('dialog[open]')?.textContent ?? ''), null, { timeout: 8000 });
    assert.deepEqual(puts, [{ power_limit_w: 380, confirm_s: 15 }]);
    assert.match(await page.locator('dialog[open]').innerText(), /Going back to the values from before in \d+ s\./);
    await page.waitForFunction(() => document.querySelector('[data-role="card-state"]')?.textContent?.trim() === 'On trial', null, { timeout: 8000 });
    // Not saved yet, and still not another program's.
    assert.match(String(await page.locator('.gpu-set[data-key="power_limit"] cd-slider').getAttribute('status')), /on trial/);
    await page.locator('dialog[open] .dlg-foot button', { hasText: 'Keep' }).click();
    await page.waitForFunction(() => !document.querySelector('dialog[open]'), null, { timeout: 8000 });
    assert.equal(done.kept, 1);
    await page.waitForFunction(() => /380 W/.test(document.querySelector('[data-role="applied-values"] li[data-key="power_limit"]')?.textContent ?? ''), null, { timeout: 8000 });
    assert.match((await page.locator('[data-role="applied-values"] li[data-key="power_limit"]').innerText()).replace(/\s+/g, ' '), /^Power limit 380 W stock 360 W$/);

    // Again, and Go back writes the values from before.
    await slide(390);
    await page.locator('[data-role="apply"] button').click();
    const again = page.locator('dialog[open]');
    await again.waitFor();
    if (/Raise/.test(await again.innerText())) await again.locator('.dlg-foot button', { hasText: 'Apply to' }).click();
    await page.waitForFunction(() => /Keep these values\?/.test(document.querySelector('dialog[open]')?.textContent ?? ''), null, { timeout: 8000 });
    await page.locator('dialog[open] .dlg-foot button', { hasText: 'Go back' }).click();
    await page.waitForFunction(() => /Back to the values from before/.test(document.querySelector('.gpu-result')?.textContent ?? ''), null, { timeout: 8000 });
    assert.equal(done.reverted, 1);

    // #/performance opens the card seen last.
    await page.evaluate(() => { location.hash = '#/home'; });
    await shows(page, 'home');
    await page.evaluate(() => { location.hash = '#/performance'; });
    await page.waitForFunction(() => location.hash === '#/performance/b', null, { timeout: 8000 });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a preset that was never applied and kept says that hotkeys and profiles skip it', async () => {
    const card = gpu('a', 'NVIDIA GeForce RTX 3090', 'nvidia', {});
    const preset = (/** @type {string} */ id, /** @type {boolean | null} */ kept) => ({ id, name: id, values: { power_limit_w: 300 }, used_by: ['Gaming'], kept });
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api: pretend({
      '/api/gpu': { gpus: [card], presets: { [card.id]: [{ id: 'default', name: 'Default', builtin: true, used_by: [] }, preset('new', false), preset('mine', true), preset('older', null)] }, profile_presets: {}, apply_at_start: false },
    }) });
    await liveService(page);
    await page.goto(`${h.url}/#/performance/${card.id}/presets`);
    await shows(page, 'performance');
    await page.waitForSelector('.gpu-preset-row[data-preset="older"]');
    const says = await page.locator('.gpu-preset-row').evaluateAll((rows) => rows.map((r) => r.querySelector('.gpu-preset-users')?.textContent ?? ''));
    const used = 'Profile “Gaming” applies it while it runs';
    assert.deepEqual(says, ['', 'Not applied yet: hotkeys and profiles skip it', used, used]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a preset’s right click shows its actions, the same as its ⋯: apply, update, rename, delete last; Default only resets; Rename runs', async () => {
    const card = gpu('a', 'NVIDIA GeForce RTX 3090', 'nvidia', {});
    /** @type {any[]} */
    const renames = [];
    const api = pretend({
      '/api/gpu': { gpus: [card], presets: { a: [{ id: 'default', name: 'Default', builtin: true, values: {} }, { id: 'p1', name: 'Quiet', values: { power_limit_w: 300 }, used_by: [] }] }, profile_presets: {}, apply_at_start: false },
      'PUT /api/gpu/a/presets/p1': (/** @type {{ body: any }} */ { body }) => { renames.push(body); return {}; },
    });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/performance/a/presets`);
    await shows(page, 'performance');
    await page.waitForSelector('.gpu-preset-row[data-preset="p1"]');
    const PANEL = 'cd-context-menu [role="menu"]:popover-open';
    const shown = () => page.evaluate((sel) => {
      const panel = document.querySelector(sel);
      return panel ? { name: panel.getAttribute('aria-label'), items: [...panel.querySelectorAll('.kit-menu-item, .kit-menu-sep')].map((el) => (el.matches('.kit-menu-sep') ? '—' : `${el.textContent?.trim()}${el.matches('.danger') ? ' (danger)' : ''}`)) } : null;
    }, PANEL);
    await page.click('.gpu-preset-row[data-preset="p1"] .gpu-preset-values', { button: 'right' });
    await page.waitForSelector(PANEL);
    const quiet = await shown();
    assert.deepEqual(quiet, { name: 'Menu for Quiet', items: ['Apply', 'Update with the card’s values now', 'Rename…', '—', 'Delete… (danger)'] });
    await page.keyboard.press('Escape');
    // Its ⋯: the same actions.
    await page.click('.gpu-preset-row[data-preset="p1"] .gpu-preset-more');
    await page.waitForSelector('.pop.menu');
    assert.deepEqual(await page.locator('.pop.menu .menu-item').allInnerTexts(), quiet?.items.filter((i) => i !== '—').map((i) => i.replace(' (danger)', '')));
    await page.keyboard.press('Escape');
    // Default: reset only.
    await page.click('.gpu-preset-row[data-preset="default"] .gpu-preset-values', { button: 'right' });
    await page.waitForFunction((sel) => document.querySelector(sel)?.getAttribute('aria-label') === 'Menu for Default', PANEL);
    assert.deepEqual((await shown())?.items, ['Reset to the defaults…']);
    await page.keyboard.press('Escape');
    // Rename, from the right click.
    await page.click('.gpu-preset-row[data-preset="p1"] .gpu-preset-values', { button: 'right' });
    await page.click(`${PANEL} .kit-menu-item:has-text("Rename")`);
    const dialog = page.locator('dialog[open]');
    await dialog.waitFor();
    await dialog.locator('input').fill('Silent');
    await dialog.getByRole('button', { name: 'Rename' }).click();
    await page.waitForFunction(() => !document.querySelector('dialog[open]'));
    for (let i = 0; i < 40 && !renames.length; i++) await new Promise((ok) => { setTimeout(ok, 50); });
    assert.deepEqual(renames, [{ name: 'Silent' }]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the tabs and their addresses: the old ones lead on; a card opens on Tune automatically, or on Set by hand without the module', async () => {
    const card = gpu('a', 'NVIDIA GeForce RTX 3090', 'nvidia', {});
    for (const installed of [true, false]) {
      const api = pretend({
        '/api/gpu': { gpus: [card], presets: {}, profile_presets: {}, apply_at_start: false },
        ...(installed ? { '/api/gpu-tune': TUNE.found } : {}),
      });
      const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
      await liveService(page);
      await page.goto(`${h.url}/#/performance/a`);
      await shows(page, 'performance');
      const first = installed ? 'tuning' : 'manual';
      /** The tab on show for an address. @param {string} hash */
      const tabAt = async (hash) => {
        await page.evaluate((x) => { location.hash = x; }, hash);
        await page.waitForFunction((x) => location.hash === x && !!document.querySelector('.gpu-card[data-tab]'), hash);
        if (installed) await page.waitForFunction(() => !!document.querySelector('cd-gpu-tune, cd-gpu-bench, .gpu-tab'));
        await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
        return page.evaluate(() => [document.querySelector('.gpu-card')?.getAttribute('data-tab'), document.querySelector('.gpu-tabs [aria-selected="true"]')?.textContent?.replace(/\s+/g, ' ').trim()]);
      };
      await page.waitForFunction((x) => document.querySelector('.gpu-card')?.getAttribute('data-tab') === x, first, { timeout: 8000 });
      const names = { tuning: 'Tune automatically', manual: 'Set by hand', presets: 'Presets', bench: 'Benchmark', start: 'Diagnostics' };
      for (const [hash, want] of /** @type {const} */ ([
        ['#/performance/a/tuning', 'tuning'], ['#/performance/a/manual', 'manual'], ['#/performance/a/presets', 'presets'], ['#/performance/a/bench', 'bench'], ['#/performance/a/start', 'start'],
        ['#/performance/a/overview', first], ['#/performance/a/nowhere', first], ['#/performance/a', first],
      ])) {
        assert.deepEqual(await tabAt(hash), [want, names[want]], `${installed ? 'installed' : 'not installed'}: ${hash}`);
      }
      // Start and diagnostics stands apart from the tabs that change the card.
      const gap = await page.evaluate(() => {
        const a = [...document.querySelectorAll('.gpu-tabs a')].map((x) => x.getBoundingClientRect());
        return [a[1].left - a[0].right, a[a.length - 1].left - a[a.length - 2].right];
      });
      assert.ok(gap[1] > gap[0] + 4, `the last tab set apart: ${gap}`);
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });

  for (const [width, height] of /** @type {const} */ ([[1440, 900], [1920, 1080], [2560, 1440]])) {
    test(`${width} px: two columns, the live side sticky without a scrollbar of its own, the tabs beside it not too wide`, async () => {
      const card = gpu('a', 'NVIDIA GeForce RTX 3090', 'nvidia', { temp_c: 61, power_w: 212.4, core_clock_mhz: 1785 });
      const { page, problems, context } = await h.page({ width, height, api: pretend({ '/api/gpu': { gpus: [card], presets: {}, profile_presets: {}, apply_at_start: false } }) });
      await liveService(page);
      await page.goto(`${h.url}/#/performance/a/manual`);
      await shows(page, 'performance');
      await page.waitForSelector('.gpu-card[data-tab="manual"] .gpu-side .gpu-trow', { timeout: 8000 });
      const look = () => page.evaluate(() => {
        const side = /** @type {HTMLElement} */ (document.querySelector('.gpu-side'));
        const work = /** @type {HTMLElement} */ (document.querySelector('.gpu-work'));
        const s = side.getBoundingClientRect();
        const w = work.getBoundingClientRect();
        const cs = getComputedStyle(side);
        return {
          beside: s.right <= w.left + 0.5 && Math.abs(s.top - w.top) < 40,
          position: cs.position, overflow: cs.overflowY,
          sideTop: Math.round(s.top), sideBottom: Math.round(s.bottom), workTop: Math.round(w.top), work: Math.round(w.width), side: Math.round(s.width),
          toggle: getComputedStyle(/** @type {Element} */ (document.querySelector('[data-role="readings"]'))).display,
          more: getComputedStyle(/** @type {Element} */ (document.querySelector('.gpu-side-more'))).display,
          rows: [...document.querySelectorAll('.gpu-trow')].map((r) => r.getAttribute('data-k')),
          lines: [...document.querySelectorAll('.gpu-trow cd-sparkline')].filter((l) => l.getBoundingClientRect().width > 40).length,
          wide: document.documentElement.scrollWidth - innerWidth,
        };
      });
      let r = await look();
      assert.equal(r.beside, true, `the live side beside the tabs: ${JSON.stringify(r)}`);
      assert.deepEqual([r.position, r.overflow], ['sticky', 'visible'], 'sticky, never scrolling on its own');
      assert.equal(r.toggle, 'none', 'no Readings button: everything shows');
      assert.notEqual(r.more, 'none');
      assert.deepEqual(r.rows, ['power', 'clock', 'temp']);
      assert.equal(r.lines, 3, 'a line of the last minutes for each');
      assert.ok(r.work <= 1170, `the tabs’ column at most about 1160 px wide: ${r.work}`);
      assert.ok(r.side >= 300 && r.side <= 470, `the live side ${r.side} px`);
      assert.ok(r.sideBottom <= height + 1, 'the live side no taller than the window');
      assert.equal(r.wide, 0);
      // The tab scrolls; the live side stays in view.
      await page.mouse.move(r.side + 200, height / 2);
      await page.locator('.gpu-set').last().scrollIntoViewIfNeeded();
      await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
      const after = await look();
      if (after.workTop < r.workTop - 50) assert.ok(after.sideTop >= 0 && after.sideTop < 120, `the live side held at the top: ${after.sideTop}`);
      // The figures don't twitch: tabular numbers.
      assert.equal(await page.locator('.gpu-trow-value').first().evaluate((e) => getComputedStyle(e).fontVariantNumeric), 'tabular-nums');
      assert.deepEqual(real(problems), []);
      await context.close();
    });
  }

  test('a live side taller than the window: no scrollbar of its own, its end, the plug’s pins, in view as the page scrolls', async () => {
    const card = { ...CARDS.astral8, id: 'a' };
    const { page, problems, context } = await h.page({ width: 1440, height: 800, api: pretend({ '/api/gpu': { gpus: [card], presets: {}, profile_presets: {}, apply_at_start: false } }) });
    await liveService(page);
    await page.goto(`${h.url}/#/performance/a/manual`);
    await shows(page, 'performance');
    await page.waitForSelector('.gpu-card[data-gpu="a"] .gpu-plug', { timeout: 8000 });
    const look = () => page.evaluate(() => {
      const side = /** @type {HTMLElement} */ (document.querySelector('.gpu-side'));
      const s = side.getBoundingClientRect();
      const p = /** @type {Element} */ (document.querySelector('.gpu-plug')).getBoundingClientRect();
      return { own: side.scrollHeight - side.clientHeight, top: s.top, bottom: s.bottom, plug: p.bottom, wide: document.documentElement.scrollWidth - innerWidth };
    });
    const at = await look();
    assert.ok(at.bottom > 800, `the live side is taller than the window: ${at.bottom}`);
    assert.deepEqual([at.own, at.wide], [0, 0], 'nothing scrolls in itself, nothing sideways');
    await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight));
    await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
    const end = await look();
    assert.ok(end.plug > 0 && end.plug <= 800 && end.bottom <= 800, `the pins in view at the page’s end: ${JSON.stringify(end)}`);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a narrow window: a strip held at the top with three numbers and what is on the card, Readings opening the map and every reading; a phone', async () => {
    const card = { ...CARDS.rtx3090, id: 'a' };
    const two = [card, { ...gpu('b', 'AMD Radeon RX 7900 XTX', 'amd', {}) }];
    for (const [width, height] of /** @type {const} */ ([[1100, 800], [390, 844]])) {
      const { page, problems, context } = await h.page({ width, height, api: pretend({ '/api/gpu': { gpus: two, presets: {}, profile_presets: {}, apply_at_start: false } }) });
      await liveService(page);
      await page.goto(`${h.url}/#/performance/a/manual`);
      await shows(page, 'performance');
      await page.waitForSelector('.gpu-card[data-tab="manual"] [data-role="strip-now"]', { timeout: 8000 });
      const look = () => page.evaluate(() => {
        const side = /** @type {HTMLElement} */ (document.querySelector('.gpu-side'));
        const vis = (/** @type {Element | null} */ e) => !!e && getComputedStyle(e).display !== 'none' && e.getBoundingClientRect().height > 0;
        const chooser = document.querySelector('[data-role="chooser"]')?.getBoundingClientRect();
        return {
          position: getComputedStyle(side).position,
          top: Math.round(side.getBoundingClientRect().top),
          height: Math.round(side.getBoundingClientRect().height),
          numbers: [...document.querySelectorAll('[data-role="strip-now"] > div')].filter(vis).map((d) => d.getAttribute('data-k')),
          onCard: vis(document.querySelector('.gpu-side [data-sec="applied"]')),
          stock: vis(document.querySelector('.gpu-side [data-role="gpu-stock"]')),
          more: vis(document.querySelector('.gpu-side-more')),
          map: vis(document.querySelector('.gpu-side .gpu-heat')),
          others: vis(document.querySelector('.gpu-side .gpu-others')),
          pressed: document.querySelector('[data-role="readings"] button')?.getAttribute('aria-pressed') ?? null,
          chooser: !!chooser && chooser.left >= 0 && chooser.right <= innerWidth,
          bar: getComputedStyle(/** @type {Element} */ (document.querySelector('.gpu-bar'))).position,
          // Apply in view: not under the phone's tab bar.
          barShown: (() => {
            const b = /** @type {Element} */ (document.querySelector('[data-role="apply"]')).getBoundingClientRect();
            const hit = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2);
            return b.bottom <= innerHeight && !!hit?.closest('[data-role="apply"]');
          })(),
          wide: document.documentElement.scrollWidth - innerWidth,
        };
      });
      let r = await look();
      const phone = width < 600;
      assert.deepEqual(r.numbers, phone ? ['temp', 'power'] : ['temp', 'power', 'clock'], `${width}: the strip's numbers`);
      assert.equal(r.onCard, true, 'what is on the card in the strip');
      assert.equal(r.stock, true, 'GPU to stock in the strip');
      assert.equal(r.more, false, 'the map and the other readings behind Readings');
      assert.equal(r.pressed, 'false');
      assert.equal(r.chooser, true, 'the chooser in the head, inside the window');
      assert.equal(r.bar, 'sticky', 'Apply and the others in view');
      assert.equal(r.barShown, true, 'Apply on screen, nothing over it');
      assert.equal(r.wide, 0, 'nothing wider than the window');
      if (!phone) {
        assert.equal(r.position, 'sticky', 'the strip held at the top');
        assert.ok(r.height < height / 2, `a strip, not the page: ${r.height} px`);
        // Scrolled: the strip stays at the top.
        await page.locator('.gpu-set').last().scrollIntoViewIfNeeded();
        await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
        const down = await look();
        assert.ok(down.top >= 0 && down.top < 120, `the strip at the top: ${down.top}`);
      }
      // Readings opens the map and every reading, and closes again.
      await page.locator('[data-role="readings"] button').click();
      await page.waitForFunction(() => document.querySelector('.gpu-side')?.hasAttribute('data-open'));
      r = await look();
      assert.deepEqual([r.more, r.map, r.others, r.pressed], [true, true, true, 'true'], `${width}: Readings open`);
      assert.deepEqual(await page.locator('.gpu-side .gpu-trow').evaluateAll((l) => l.map((e) => e.getAttribute('data-k'))), ['power', 'clock', 'temp', 'hotspot', 'vram'], 'those with a line: the temperatures apart, under the map');
      assert.equal(r.wide, 0);
      await page.locator('[data-role="readings"] button').click();
      await page.waitForFunction(() => !document.querySelector('.gpu-side')?.hasAttribute('data-open'));
      assert.deepEqual(await unnamedControls(page), []);
      assert.deepEqual(real(problems), []);
      await context.close();
    }

    // One card: no chooser, and #/performance shows it.
    const solo = await h.page({ width: 1280, height: 900, api: pretend({ '/api/gpu': { gpus: [card], presets: {}, profile_presets: {}, apply_at_start: false } }) });
    await liveService(solo.page);
    await solo.page.goto(`${h.url}/#/performance`);
    await shows(solo.page, 'performance');
    await solo.page.waitForSelector('.gpu-card[data-gpu="a"]');
    const one = await solo.page.evaluate(() => ({ chooser: !!document.querySelector('[data-role="chooser"]'), hash: location.hash, name: document.querySelector('.gpu-card h2')?.textContent }));
    assert.deepEqual(one, { chooser: false, hash: '#/performance', name: CARDS.rtx3090.name });
    assert.deepEqual(real(solo.problems), []);
    await solo.context.close();
  });
});
