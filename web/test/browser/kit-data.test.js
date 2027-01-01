// The kit's data components (js/kit/: readings, graphs, tables, sensors, fans,
// power pins and device drawings) on the kit page (#/kit) in a browser: each in
// its states without errors or policy violations, named for screen readers and
// quiet between polls, worked with the keyboard, laid out from 280 to 5120 px
// in both themes, drawing only what shows, and drawing again when the theme
// changes, a theme from the theme engine included.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls, until } from './harness.js';

const skip = await skipReason();

/** The light pane of the kit page: every sample is in it once. */
const L = 'cd-section[data-theme="light"]';
/** The composed example, under the panes: it follows the page's theme. */
const C = '.kit-composed';
const TAGS = ['cd-stat', 'cd-gauge', 'cd-meter', 'cd-sparkline', 'cd-graph', 'cd-legend', 'cd-table', 'cd-sensor-card',
  'cd-sensor-row', 'cd-fans', 'cd-pins', 'cd-gpu-map', 'cd-clock-chart', 'cd-run-charts', 'cd-timeline', 'cd-device-art'];
const READY = `${L} cd-graph .kit-graph-plot`;

/**
 * How many pixels of a screenshot are near each colour (within 8 per channel), read
 * in a blank page of the same browser (as appearance-css.test.js counts them).
 * @param {import('playwright-core').BrowserContext} context @param {Buffer} png @param {string[]} colours  #rrggbb
 */
async function countColours(context, png, colours) {
  const blank = await context.newPage();
  try {
    return await blank.evaluate(async ({ b64, colours: want }) => {
      const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
      const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
      const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
      const g = /** @type {OffscreenCanvasRenderingContext2D} */ (canvas.getContext('2d'));
      g.drawImage(bitmap, 0, 0);
      const d = g.getImageData(0, 0, canvas.width, canvas.height).data;
      const rgb = want.map((x) => [1, 3, 5].map((i) => Number.parseInt(x.slice(i, i + 2), 16)));
      const counts = rgb.map(() => 0);
      for (let i = 0; i < d.length; i += 4) {
        rgb.forEach(([r, gr, b], k) => { if (Math.abs(d[i] - r) <= 8 && Math.abs(d[i + 1] - gr) <= 8 && Math.abs(d[i + 2] - b) <= 8) counts[k]++; });
      }
      return { total: d.length / 4, counts };
    }, { b64: png.toString('base64'), colours });
  } finally {
    await blank.close();
  }
}

/**
 * What a canvas shows: how many pixels are drawn at all, how many in a colour
 * (an LED that is lit), how many white, and a digest of every pixel.
 * @param {import('playwright-core').Page} page @param {string} sel
 */
function pixels(page, sel) {
  return page.evaluate((s) => {
    const c = /** @type {HTMLCanvasElement | null} */ (document.querySelector(s));
    if (!c || !c.width) return null;
    const d = /** @type {CanvasRenderingContext2D} */ (c.getContext('2d')).getImageData(0, 0, c.width, c.height).data;
    let drawn = 0, coloured = 0, white = 0, sum = 0;
    for (let i = 0; i < d.length; i += 4) {
      sum = (sum * 31 + d[i] + 2 * d[i + 1] + 3 * d[i + 2] + 5 * d[i + 3]) >>> 0;
      if (d[i + 3] < 128) continue;
      drawn++;
      const hi = Math.max(d[i], d[i + 1], d[i + 2]), lo = Math.min(d[i], d[i + 1], d[i + 2]);
      if (hi - lo > 90) coloured++;
      if (lo > 235) white++;
    }
    return { drawn, coloured, white, sum };
  }, sel);
}

/**
 * Counts how often a canvas is painted from now on (each painting clears it
 * first), in `window.paints[name]`.
 * @param {import('playwright-core').Page} page @param {string} sel @param {string} name
 */
function countPaints(page, sel, name) {
  return page.evaluate(([s, n]) => {
    const w = /** @type {any} */ (window);
    w.paints ||= {};
    w.paints[n] = 0;
    const ctx = /** @type {any} */ (/** @type {HTMLCanvasElement} */ (document.querySelector(s)).getContext('2d'));
    const clear = ctx.clearRect;
    ctx.clearRect = function (/** @type {any[]} */ ...a) {
      w.paints[n]++;
      return clear.apply(this, a);
    };
  }, [sel, name]);
}

const paints = (/** @type {import('playwright-core').Page} */ page, /** @type {string} */ name) =>
  page.evaluate((n) => /** @type {any} */ (window).paints[n], name);

const pause = (/** @type {number} */ ms) => new Promise((ok) => setTimeout(ok, ms));

/**
 * How many pixels of a canvas are drawn in a colour (any CSS colour), give or
 * take a little for smoothing.
 * @param {import('playwright-core').Page} page @param {string} sel @param {string} colour
 */
function pixelsIn(page, sel, colour) {
  return page.evaluate(([s, c]) => {
    const canvas = /** @type {HTMLCanvasElement} */ (document.querySelector(s));
    const k = /** @type {CanvasRenderingContext2D} */ (document.createElement('canvas').getContext('2d'));
    k.fillStyle = c;
    const hex = String(k.fillStyle);
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
    const d = /** @type {CanvasRenderingContext2D} */ (canvas.getContext('2d')).getImageData(0, 0, canvas.width, canvas.height).data;
    let n = 0;
    for (let i = 0; i < d.length; i += 4) if (d[i + 3] > 200 && Math.abs(d[i] - r) < 12 && Math.abs(d[i + 1] - g) < 12 && Math.abs(d[i + 2] - b) < 12) n++;
    return n;
  }, [sel, colour]);
}

describe('the kit’s data components', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  for (const scheme of /** @type {const} */ (['light', 'dark'])) {
    test(`${scheme}: each shows in its states, without errors, named for screen readers`, async () => {
      const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme });
      await page.goto(`${h.url}/#/kit`);
      await page.waitForSelector(READY);
      const r = await page.evaluate(([sel, tags]) => {
        const q = (/** @type {string} */ s) => [...document.querySelectorAll(`${sel} ${s}`)];
        const text = (/** @type {Element | null | undefined} */ e) => (e?.textContent ?? '').replace(/\s+/g, ' ').trim();
        return {
          absent: tags.filter((t) => !document.querySelector(`${sel} ${t}`)),
          // Gauges, meters and pins: each a meter with a name and its value in words.
          meters: q('[role="meter"]').filter((m) => !m.getAttribute('aria-label') || !m.getAttribute('aria-valuetext')).length,
          hot: q('cd-pins[label="12V-2x6, a pin high"] [role="meter"]').map((m) => m.getAttribute('aria-valuetext')),
          gauge: q('cd-gauge[label="GPU temperature"] [role="meter"]').map((m) => m.getAttribute('aria-valuetext')),
          // A graph is a slider its cursor moves on.
          graphs: q('cd-graph .kit-graph-plot').map((p) => `${p.getAttribute('role')}:${p.getAttribute('aria-label')}`).slice(0, 3),
          art: q('cd-device-art [role="img"]').map((i) => i.getAttribute('aria-label')),
          // A thermal map: one image named with every value; the memory written once.
          maps: q('cd-gpu-map [role="img"]').map((i) => i.getAttribute('aria-label')),
          hotMemory: q('cd-gpu-map[label="Thermal map, RTX 4090, memory hot"] .kit-gmap-chips').map((m) => m.getAttribute('data-tone')),
          chips: q('cd-gpu-map').map((m) => m.querySelectorAll('.kit-gmap-chip').length),
          switches: q('cd-gpu-map').map((m) => !!m.querySelector('cd-segmented')),
          memoryValues: q('cd-gpu-map').map((m) => m.querySelectorAll('.kit-gmap-mem-value').length),
          fans: q('cd-fans:not([loading]) [role="row"]').map(text),
          fansHead: text(q('cd-fans:not([loading]) .kit-tile-tone')[0]),
          sensors: q('cd-sensor-card[heading="Processor"] .kit-sensor-open').map(text),
          sorted: q('cd-table th[aria-sort]').map((t) => `${text(t)} ${t.getAttribute('aria-sort')}`),
          timeline: q('cd-timeline[label="What happened"] [role="toolbar"]').map((t) => t.getAttribute('aria-label')),
          // Voltage and clock: one control named with where the card was mostly, how the values went, the errors and the crash.
          charts: q('cd-clock-chart .kit-cc-plot').map((i) => `${i.getAttribute('role')}: ${String(i.getAttribute('aria-label')).replaceAll('\u00a0', ' ')}`),
          chartModes: q('cd-clock-chart .kit-cc').map((c) => `${c.getAttribute('data-mode')} ${c.querySelectorAll('.kit-cc-pin[data-wrong]').length}/${c.querySelectorAll('.kit-cc-pin[data-crash]').length}`),
          tried: q('cd-clock-chart[label="A search"] .kit-cc-list li').map(text),
          runCharts: q('cd-run-charts .kit-rc-panel').map((p) => text(p.querySelector('.kit-rc-head'))),
          runLimits: q('cd-run-charts .kit-rc-limit').length,
        };
      }, /** @type {const} */ ([L, TAGS]));
      assert.deepEqual(r.absent, [], 'every data component has a sample');
      assert.equal(r.meters, 0, 'every meter has a name and a value in words');
      assert.deepEqual(r.hot, ['8.8 A', '9.9 A, Warning', '8.6 A', '8.1 A', '7.4 A', '8.2 A']);
      assert.match(String(r.gauge[0]), /^87\.0 °C, Warning, warns at 83\.0 °C, limit 90\.0 °C$/);
      assert.deepEqual(r.graphs, ['slider:Temperatures', 'slider:Power and pump', 'slider:GPU core, loading']);
      assert.deepEqual(r.art, ['SL-INF fan', 'Galahad II LCD', 'Q6 HE keyboard', 'Memory, slot A2, lighting off', 'Graphics card, identifying',
        'Desk strip, Disconnected', 'Wireless fan 3, Runs its own lighting', 'Waiting for its drawing']);
      assert.deepEqual(r.maps, [
        'Thermal map, RX 7900 XTX: GPU 63 °C, hot spot 86 °C, cache dies 71 °C, VRAM 74 °C, core VRM 68 °C, SoC VRM 55 °C, memory VRM 64 °C, 12 memory chips',
        'Thermal map, RTX 3090: GPU 62 °C, hot spot 74 °C, VRAM 78 °C, 12 memory chips on each side',
        'Thermal map, RTX 4090, memory hot: GPU 71 °C, hot spot 84 °C, VRAM 98 °C, 12 memory chips',
        'Thermal map, ROG Astral: GPU 38 °C, top of the board 40 °C, left of the board 39 °C, right of the board 40 °C, bottom of the board 41 °C, 12V-2x6 583 W, 16 memory chips',
      ]);
      assert.deepEqual(r.hotMemory, ['warn'], 'memory from 95 °C in the warning’s colour');
      assert.deepEqual(r.memoryValues, [1, 1, 1, 0], 'one memory value per card, never one per chip; none where none is reported');
      assert.deepEqual(r.chips, [12, 12, 12, 16]);
      assert.deepEqual(r.switches, [false, true, false, false], 'Front / Back only for chips on both sides');
      assert.ok(r.fans.includes('Wireless 3 · top Stopped 45 %'), r.fans.join(' | '));
      assert.ok(r.fans.includes('GPU fans Off 0 %'), r.fans.join(' | '));
      assert.equal(r.fansHead, '1 stopped');
      assert.ok(r.sensors.includes('CPU fanStopped'), r.sensors.join(' | '));
      assert.deepEqual(r.sorted, ['Now descending']);
      assert.deepEqual(r.timeline, ['What happened']);
      assert.deepEqual(r.charts, [
        'slider: A search: Stock mostly 2,730 MHz at 1,010 mV; +180 MHz mostly 2,820 MHz at 975 mV, 75 mV less than stock at the same clock; Held: +60 MHz and +120 MHz; Didn’t hold: +240 MHz',
        'slider: A search, voltage not read: Stock mostly 2,730 MHz; +180 MHz mostly 2,820 MHz; Held: +60 MHz and +120 MHz; Didn’t hold: +240 MHz',
        'slider: A saved run: Now mostly 1,905–1,920 MHz at 900–912.5 mV; 1 wrong result',
        'slider: A saved run, voltage not read: Now mostly 1,905–1,920 MHz; 1 wrong result',
        'slider: Where it crashed: Now mostly 1,890 MHz at 895 mV; Crashed here: 1,783 MHz at 875 mV',
        'img: Nothing yet: Nothing under load yet',
      ]);
      assert.deepEqual(r.chartModes, ['volt 0/0', 'time 0/0', 'volt 1/0', 'bars 1/0', 'volt 0/1', 'none 0/0'], 'wrong results and the crash marked in their places');
      // Stock first, then the newest: how it went, and how much less voltage it needed at the same clock.
      assert.deepEqual(r.tried, ['Stock', '+180 MHz Now 75 mV less', '+240 MHz 1 wrong result 95 mV less', '+120 MHz Held 50 mV less', '+60 MHz Held 25 mV less']);
      assert.deepEqual(r.runCharts.map((x) => x.replace(/[\d,.]+/g, '#')), ['Power # W limit # W', 'Core clock # MHz', 'GPU temperature # °C', 'Highest pin # A rated # A']);
      assert.equal(r.runLimits, 2, 'the power limit and what a pin is rated for');
      assert.deepEqual(await unnamedControls(page), []);
      assert.deepEqual(problems, []);
      await context.close();
    });
  }

  test('values are read on request: nothing announces itself, and a graph’s value holds still between polls', async () => {
    const { page, problems, context } = await h.page({ width: 1600, height: 1000 });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(READY);
    const live = await page.evaluate((tags) => [...document.querySelectorAll(tags.map((t) => `${t} :is([aria-live], [role="status"], [role="alert"], [role="log"], [role="timer"], [role="marquee"])`).join(','))].length, TAGS);
    assert.equal(live, 0, 'no live regions in the data components');
    const plot = `${L} cd-graph[label="Temperatures"] .kit-graph-plot`;
    const said = () => page.getAttribute(plot, 'aria-valuetext');
    const idle = await said();
    await page.focus(plot);
    await page.keyboard.press('End');
    const read = await said();
    assert.notEqual(read, idle);
    // Two polls later (the pretend PC moves once a second) it still says the same.
    await pause(2300);
    assert.equal(await said(), read);
    assert.deepEqual(problems, []);
    await context.close();
  });

  describe('with the keyboard', () => {
    /** @type {import('playwright-core').Page} */
    let page;
    /** @type {string[]} */
    let problems;
    before(async () => {
      ({ page, problems } = await h.page({ width: 1600, height: 1000 }));
      await page.goto(`${h.url}/#/kit`);
      await page.waitForSelector(READY);
      // What the components tell their owners, in order.
      await page.evaluate(() => {
        const w = /** @type {any} */ (window);
        w.told = [];
        for (const type of ['open', 'graph', 'select', 'sort', 'columns', 'toggle']) {
          document.addEventListener(type, (e) => {
            const t = /** @type {HTMLElement} */ (e.target);
            const d = /** @type {CustomEvent} */ (e).detail;
            if (t.localName?.startsWith('cd-')) w.told.push(`${type} ${t.localName} ${JSON.stringify(d?.event?.label ?? d)}`);
          }, true);
        }
      });
    });
    const told = () => page.evaluate(() => /** @type {any} */ (window).told.splice(0));
    const focused = () => page.evaluate(() => (document.activeElement?.getAttribute('aria-label') || document.activeElement?.textContent || '').replace(/\s+/g, ' ').trim());
    /** The time a graph's cursor reads, in seconds of the day. @param {string | null} text */
    const secs = (text) => {
      // As the reader's clock writes it: 15:04:05, or 3:04:05 PM.
      const m = /^(\d{1,2}):(\d\d):(\d\d)(?: ([AP])M)?/.exec(String(text));
      assert.ok(m, `a time in ${text}`);
      const hour = m[4] ? (Number(m[1]) % 12) + (m[4] === 'P' ? 12 : 0) : Number(m[1]);
      return hour * 3600 + Number(m[2]) * 60 + Number(m[3]);
    };
    /** How many seconds `text` is before `last`, also across midnight. @param {string | null} last @param {string | null} text */
    const back = (last, text) => (secs(last) - secs(text) + 86400) % 86400;

    test('a graph: arrows read the values, Home and End, plus zooms and 0 goes back, Escape; the graphs it is synced with follow', async () => {
      const g = `${L} cd-graph[label="Temperatures"]`;
      const other = `${L} cd-graph[label="Power and pump"]`;
      const plot = `${g} .kit-graph-plot`;
      const said = () => page.getAttribute(plot, 'aria-valuetext');
      await page.focus(plot);
      await page.keyboard.press('End');
      const last = await said();
      assert.match(String(last), /^\d{1,2}:\d\d:\d\d(?: [AP]M)?: CPU package \d+\.\d °C, GPU core \d+\.\d °C, Coolant \d+\.\d °C$/);
      // The page's newest readings come by a timer, which skips a second on a busy computer.
      const about = (/** @type {number} */ s, /** @type {number} */ want) => s >= want && s <= want + 3;
      await page.keyboard.press('ArrowLeft');
      const one = await said();
      assert.ok(one !== last && about(back(last, one), 1), `one reading back: ${last}, ${one}`);
      await page.keyboard.press('Shift+ArrowLeft');
      const eleven = await said();
      assert.ok(about(back(last, eleven), 11), `ten more with Shift: ${last}, ${eleven}`);
      // The graph and timeline in its group show the same moment.
      await until(page, (s) => !document.querySelector(s)?.hidden, `${other} .kit-graph-tip`);
      assert.equal(await page.getAttribute(`${L} cd-timeline[label="What happened"]`, 'data-cursor'), '', 'the timeline shows the cursor');
      await page.keyboard.press('Home');
      assert.ok(back(last, await said()) >= 590, 'Home goes to the first value, ten minutes back');
      // Zoom in and out again; the synced graph zooms with it.
      assert.equal(await page.isVisible(`${g} .kit-graph-reset`), false);
      await page.keyboard.press('+');
      assert.equal(await page.isVisible(`${g} .kit-graph-reset`), true);
      assert.equal(await page.isVisible(`${other} .kit-graph-reset`), true);
      await page.keyboard.press('PageUp');
      await page.keyboard.press('0');
      assert.equal(await page.isVisible(`${g} .kit-graph-reset`), false);
      await page.keyboard.press('Escape');
      assert.equal(await said(), 'Press an arrow key to read the values.');
      // The graphs draw in the next frame: then the synced one's cursor is gone too.
      await until(page, (s) => document.querySelector(s)?.hidden, `${other} .kit-graph-tip`);
    });

    test('a legend hides and shows a reading', async () => {
      await told();
      const first = `${L} cd-graph[label="Temperatures"] .kit-legend-toggle >> nth=0`;
      await page.locator(first).focus();
      await page.keyboard.press('Space');
      assert.equal(await page.locator(first).getAttribute('aria-pressed'), 'false');
      await page.keyboard.press('Enter');
      assert.equal(await page.locator(first).getAttribute('aria-pressed'), 'true');
      // The legend tells its graph, and the graph its owner.
      assert.deepEqual(await told(), ['toggle cd-legend {"key":"cpu","hidden":true}', 'toggle cd-graph {"key":"cpu","hidden":true}',
        'toggle cd-legend {"key":"cpu","hidden":false}', 'toggle cd-graph {"key":"cpu","hidden":false}']);
    });

    test('a timeline: arrows go through its events and put the graphs’ cursor on them; Enter picks one', async () => {
      await told();
      const tl = `${L} cd-timeline[label="What happened"]`;
      await page.focus(`${tl} .kit-tl-mark[tabindex="0"]`);
      await page.keyboard.press('Home');
      assert.match(await focused(), /^Profile: Quiet, \d{1,2}:\d\d:\d\d(?: [AP]M)?$/);
      await page.keyboard.press('ArrowRight');
      assert.match(await focused(), /^Game started, /);
      // The graphs of its group show that moment.
      const at = /, (\d{1,2}:\d\d:\d\d(?: [AP]M)?)$/.exec(await focused())?.[1];
      assert.match(String(await page.getAttribute(`${L} cd-graph[label="Temperatures"] .kit-graph-plot`, 'aria-valuetext')), new RegExp(`^${at}`));
      await page.keyboard.press('End');
      assert.match(await focused(), /^Pump to 70 %, /);
      await page.keyboard.press('Enter');
      assert.deepEqual(await told(), ['select cd-timeline "Pump to 70 %"']);
      assert.deepEqual(await page.evaluate((s) => [...document.querySelectorAll(`${s} .kit-tl-mark`)].map((m) => m.getAttribute('tabindex')), tl), ['-1', '-1', '-1', '0']);
    });

    test('a table sorts by any column and picks its columns', async () => {
      await told();
      const t = `${L} cd-table[label="Every reading"]`;
      const sorted = () => page.evaluate((s) => [...document.querySelectorAll(`${s} th[aria-sort]`)].map((x) => `${x.textContent?.trim()} ${x.getAttribute('aria-sort')}`), t);
      /** The table's column of `name` as numbers, top to bottom. */
      const column = (/** @type {string} */ name) => page.evaluate(([s, n]) => {
        const heads = [...document.querySelectorAll(`${s} thead th`)].map((x) => x.textContent?.trim());
        const i = heads.indexOf(n);
        return [...document.querySelectorAll(`${s} tbody tr`)].map((r) => r.children[i]?.textContent?.replace(/[^\d.]/g, '') || '')
          .filter(Boolean).map(Number);
      }, [t, name]);
      await page.focus(`${t} th:nth-child(4) .kit-table-sort`);
      assert.match(await focused(), /^Min/);
      await page.keyboard.press('Enter');
      assert.deepEqual(await sorted(), ['Min ascending']);
      const up = await column('Min');
      assert.deepEqual(up, [...up].sort((a, b) => a - b));
      await page.keyboard.press('Enter');
      assert.deepEqual(await sorted(), ['Min descending']);
      const down = await column('Min');
      assert.deepEqual(down, [...down].sort((a, b) => b - a));
      assert.match(String(await page.textContent(`${t} caption`)), /sorted by Min/i);
      // The column picker: the Kind column comes in.
      await page.focus(`${t} .kit-table-pick`);
      await page.keyboard.press('Enter');
      assert.equal(await page.getAttribute(`${t} .kit-table-pick`, 'aria-expanded'), 'true');
      await page.focus(`${t} cd-checkbox[label="Kind"] input`);
      await page.keyboard.press('Space');
      assert.ok((await page.evaluate((s) => [...document.querySelectorAll(`${s} thead th`)].map((x) => x.textContent?.trim()), t)).includes('Kind'));
      assert.deepEqual(await told(), ['sort cd-table {"key":"min","dir":"asc"}', 'sort cd-table {"key":"min","dir":"desc"}', 'columns cd-table {"hidden":[]}']);
      // Its header stays while the rows scroll, in a region that scrolls with the keyboard.
      assert.equal(await page.evaluate((s) => getComputedStyle(/** @type {Element} */ (document.querySelector(`${s} thead th`))).position, t), 'sticky');
      assert.equal(await page.getAttribute(`${t} .kit-table-scroll`, 'tabindex'), '0');
    });

    test('a sensor card: rows step with the arrows, Enter opens one and G graphs it', async () => {
      await told();
      const card = `${L} cd-sensor-card[heading="Processor"]`;
      await page.focus(`${card} .kit-sensor-open[tabindex="0"]`);
      await page.keyboard.press('Home');
      assert.equal(await focused(), 'CPU package');
      await page.keyboard.press('ArrowDown');
      assert.equal(await focused(), 'Hot spot');
      await page.keyboard.press('Enter');
      await page.keyboard.press('g');
      await page.keyboard.press('End');
      assert.equal(await focused(), 'Core voltage');
      assert.deepEqual(await told(), ['open cd-sensor-card {"key":"cpu.hot"}', 'graph cd-sensor-card {"key":"cpu.hot"}']);
      // Only one row is in the Tab order.
      assert.equal(await page.locator(`${card} .kit-sensor-open[tabindex="0"]`).count(), 1);
    });

    test('nothing went wrong on the way', () => {
      assert.deepEqual(problems, []);
    });
  });

  test('device drawings: lit in colour when live, dark when off, white when identifying, none when disconnected', async () => {
    const { page, problems, context } = await h.page({ width: 1600, height: 1000 });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(READY);
    const art = (/** @type {string} */ label) => `${L} cd-device-art:has([aria-label^="${label}"]) canvas`;
    await page.locator(`${L} cd-card[heading="Device art"]`).scrollIntoViewIfNeeded();
    await until(page, (s) => {
      const c = /** @type {HTMLCanvasElement | null} */ (document.querySelector(s));
      return !!c && c.width > 1;
    }, art('SL-INF fan'));
    // Each draws once it shows (the clock's next frame).
    await pause(400);
    const fan = await pixels(page, art('SL-INF fan'));
    const aio = await pixels(page, art('Galahad II LCD'));
    const keys = await pixels(page, art('Q6 HE keyboard'));
    const off = await pixels(page, art('Memory, slot A2'));
    const ident = await pixels(page, art('Graphics card'));
    const gone = await pixels(page, art('Desk strip'));
    const own = await pixels(page, art('Wireless fan 3'));
    assert.ok(fan && fan.coloured > 50, `the live fan is lit: ${JSON.stringify(fan)}`);
    assert.ok(aio && aio.coloured > 50, `the cooler is lit: ${JSON.stringify(aio)}`);
    assert.ok(keys && keys.coloured > 500, `the keyboard shows its own colours: ${JSON.stringify(keys)}`);
    assert.ok(off && off.drawn > 0 && off.coloured === 0, `off: dark LEDs only: ${JSON.stringify(off)}`);
    assert.ok(ident && ident.white > 20 && ident.coloured === 0, `identify: white (steady, with less motion): ${JSON.stringify(ident)}`);
    assert.ok(gone && gone.drawn === 0, `disconnected: no LEDs: ${JSON.stringify(gone)}`);
    assert.ok(own && own.coloured === 0, `not driven by effects: dark: ${JSON.stringify(own)}`);
    assert.equal(await page.isVisible(`${L} cd-device-art[state="disconnected"] .kit-art-badge`), true);
    assert.equal(await page.locator(`${L} cd-device-art image.kit-art-picture`).count(), 1, 'the cooler’s screen shows its picture');

    // The live one follows the frames; the one with colours of its own isn't painted again for nothing.
    await countPaints(page, art('Q6 HE keyboard'), 'keys');
    const before = fan.sum;
    await until(page, ([s, sum]) => {
      // (Reads the canvas back as often as it asks; Chromium warns about that, which is the test's doing.)
      const c = /** @type {HTMLCanvasElement} */ (document.querySelector(String(s)));
      const d = /** @type {CanvasRenderingContext2D} */ (c.getContext('2d')).getImageData(0, 0, c.width, c.height).data;
      let x = 0;
      for (let i = 0; i < d.length; i += 4) x = (x * 31 + d[i] + 2 * d[i + 1] + 3 * d[i + 2] + 5 * d[i + 3]) >>> 0;
      return x !== sum;
    }, [art('SL-INF fan'), before], 6000);
    assert.equal(await paints(page, 'keys'), 0);
    assert.deepEqual(problems.filter((p) => !p.includes('willReadFrequently')), []);
    await context.close();
  });

  test('in forced colours (a Windows contrast theme) the filled part of fan bars, meters and pins is drawn in the text colour', async () => {
    const { page, problems, context } = await h.page({ width: 1600, height: 1000 });
    await page.emulateMedia({ forcedColors: 'active' });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(READY);
    await page.waitForSelector('cd-fans .kit-fan-bar > i');
    const r = await page.evaluate(() => {
      const probe = document.body.appendChild(document.createElement('span'));
      probe.style.cssText = 'color: CanvasText; background: Canvas';
      const [ink, canvas] = [getComputedStyle(probe).color, getComputedStyle(probe).backgroundColor];
      probe.remove();
      const fills = ['cd-fans .kit-fan-bar > i', 'cd-meter .kit-meter-fill', 'cd-pins .kit-pin-bar > i']
        .map((sel) => [sel, [...document.querySelectorAll(sel)].map((e) => getComputedStyle(e).backgroundColor)]);
      return { ink, canvas, fills };
    });
    assert.notEqual(r.ink, r.canvas);
    for (const [sel, colours] of r.fills) {
      assert.ok(colours.length > 0, `${sel}: none on the page`);
      assert.deepEqual([...new Set(colours)], [r.ink], `${sel}: drawn in the text colour`);
    }
    // The picture: the fan bars' filled parts are there in pixels.
    const bars = page.locator('cd-fans').first();
    await bars.scrollIntoViewIfNeeded();
    const png = await bars.screenshot();
    const hex = `#${(r.ink.match(/\d+/g) ?? []).slice(0, 3).map((n) => Number(n).toString(16).padStart(2, '0')).join('')}`;
    const { counts } = await countColours(context, png, [hex]);
    const bar = await page.locator('cd-fans .kit-fan-bar > i').first().boundingBox();
    assert.ok(bar && counts[0] > bar.width * bar.height, `${counts[0]} pixels in ${hex}`);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('drawing stops out of view and starts again in view', async () => {
    const { page, problems, context } = await h.page({ width: 1600, height: 1000 });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(READY);
    const graph = `${L} cd-graph[label="Temperatures"]`;
    const fan = `${L} cd-device-art:has([aria-label="SL-INF fan"])`;
    await page.locator(graph).scrollIntoViewIfNeeded();
    await until(page, (s) => /** @type {HTMLCanvasElement} */ (document.querySelector(s))?.width > 1, `${graph} .kit-graph-base`);
    await countPaints(page, `${graph} .kit-graph-base`, 'graph');
    await until(page, () => /** @type {any} */ (window).paints.graph > 0, undefined, 3000);
    // Out of view: the readings go on, nothing is painted.
    await page.evaluate(() => window.scrollTo(0, 0));
    await pause(300);
    await countPaints(page, `${graph} .kit-graph-base`, 'graph');
    await page.locator(fan).scrollIntoViewIfNeeded();
    await until(page, (s) => /** @type {HTMLCanvasElement} */ (document.querySelector(s))?.width > 1, `${fan} canvas`);
    await page.evaluate(() => window.scrollTo(0, 0));
    await pause(300);
    await countPaints(page, `${fan} canvas`, 'fan');
    await pause(2300);
    assert.equal(await paints(page, 'graph'), 0, 'the graph out of view');
    assert.equal(await paints(page, 'fan'), 0, 'the drawing out of view');
    // In view again: both catch up.
    await page.locator(graph).scrollIntoViewIfNeeded();
    await until(page, () => /** @type {any} */ (window).paints.graph > 0, undefined, 3000);
    await page.locator(fan).scrollIntoViewIfNeeded();
    await until(page, () => /** @type {any} */ (window).paints.fan > 0, undefined, 3000);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('canvases take the theme’s colours again when it changes, and only then', async () => {
    const { page, problems, context } = await h.page({ width: 1600, height: 1000 });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(READY);
    // A day of history: nothing in it moves, so it is painted again only for its colours.
    const base = `${L} cd-graph[label="The last 24 hours"] .kit-graph-base`;
    await page.locator(base).scrollIntoViewIfNeeded();
    await until(page, (s) => /** @type {HTMLCanvasElement} */ (document.querySelector(s))?.width > 1, base);
    await pause(400);
    const light = await pixels(page, base);
    await countPaints(page, base, 'day');
    await pause(2300);
    assert.equal(await paints(page, 'day'), 0, 'not painted again while nothing changes');
    // The theme changes as the shell changes it: on <html>.
    await page.evaluate((s) => {
      /** @type {HTMLElement} */ (document.querySelector(s)).dataset.theme = 'dark';
      document.documentElement.dataset.theme = 'light';
    }, L);
    await until(page, () => /** @type {any} */ (window).paints.day > 0, undefined, 2000);
    const dark = await pixels(page, base);
    assert.notEqual(dark?.sum, light?.sum, 'painted in the dark theme’s colours');
    assert.deepEqual(problems, []);
    await context.close();
  });

  /** Whether the canvas shows the colour within two seconds: a graph also paints by itself, so its first paint may be one from before the theme. */
  const showsColour = async (/** @type {any} */ page, /** @type {string} */ selector, /** @type {string} */ colour) => {
    const end = Date.now() + 2000;
    while (await pixelsIn(page, selector, colour) <= 20) {
      if (Date.now() > end) return false;
      await pause(50);
    }
    return true;
  };

  test('canvases take the colours of a theme the engine applies, on a part of the page or on the whole of it', async () => {
    const { page, problems, context } = await h.page({ width: 1600, height: 1000 });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(READY);
    const base = `${L} cd-graph[label="The last 24 hours"] .kit-graph-base`;
    await page.locator(base).scrollIntoViewIfNeeded();
    await until(page, (s) => /** @type {HTMLCanvasElement} */ (document.querySelector(s))?.width > 1, base);
    await pause(400);
    await countPaints(page, base, 'day');
    // A theme from the engine on the light pane: its roles set on an element,
    // which no attribute of <html> shows, so the theme's code tells the kit.
    const first = await page.evaluate(async (s) => {
      const E = await import('/js/theme/engine.js');
      const { setRoles } = await import('/js/theme/apply.js');
      const { colorsChanged } = await import('/js/kit/clock.js');
      const r = E.resolve(E.fromTwo('Test', '#0f1a14', '#ff7a1a'));
      setRoles(r.roles, /** @type {HTMLElement} */ (document.querySelector(s)));
      colorsChanged();
      return r.roles['series-1'];
    }, L);
    await until(page, () => /** @type {any} */ (window).paints.day > 0, undefined, 2000);
    assert.ok(await showsColour(page, base, first), `the day's readings in the theme's first series colour (${first})`);
    // On <html>, as Settings → Appearance shows a theme: the composed dashboard follows it.
    const graph = `${C} cd-graph .kit-graph-base`;
    await page.locator(graph).scrollIntoViewIfNeeded();
    await countPaints(page, graph, 'dash');
    const second = await page.evaluate(async () => {
      const E = await import('/js/theme/engine.js');
      const { showOnPage } = await import('/js/theme/apply.js');
      const r = E.resolve(E.fromTwo('Test', '#f4f1ea', '#0d8a7a'));
      showOnPage(r.roles, { dark: r.dark });
      return r.roles['series-1'];
    });
    await until(page, () => /** @type {any} */ (window).paints.dash > 0, undefined, 2000);
    assert.ok(await showsColour(page, graph, second), `the dashboard's readings in the theme's first series colour (${second})`);
    assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), 'light');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('from 280 to 5120 px in both themes, everything fits: the page, each component in its card, the composed dashboard', async () => {
    for (const [width, scheme] of /** @type {const} */ ([[280, 'light'], [390, 'dark'], [1280, 'light'], [1920, 'dark'], [2560, 'light'], [5120, 'dark']])) {
      const { page, problems, context } = await h.page({ width, height: 900, scheme });
      await page.goto(`${h.url}/#/kit`);
      await page.waitForSelector(READY);
      await page.waitForSelector(`${C} cd-graph .kit-graph-plot`);
      const r = await page.evaluate(([tags, composed]) => {
        const out = [];
        const name = (/** @type {Element} */ el) => `${el.localName}[${el.getAttribute('label') || el.getAttribute('heading') || ''}]`;
        for (const el of document.querySelectorAll(tags.join(','))) {
          const b = el.getBoundingClientRect();
          if (!b.width) continue;
          const card = el.parentElement?.closest('cd-card, cd-stack, cd-section');
          const c = card?.getBoundingClientRect();
          if (c && (b.left < c.left - 0.5 || b.right > c.right + 0.5)) out.push(`${name(el)} sticks out of its card by ${Math.max(c.left - b.left, b.right - c.right).toFixed(1)} px`);
          // Nothing in it runs wider than it (a table scrolls in its own region).
          if (el.localName !== 'cd-table' && el.scrollWidth > el.clientWidth + 1) out.push(`${name(el)} runs ${el.scrollWidth - el.clientWidth} px wider than it is`);
        }
        // In the composed dashboard, each component fills its card and stays in it.
        for (const el of document.querySelectorAll(`${composed} [fill]`)) {
          const b = el.getBoundingClientRect();
          const c = /** @type {Element} */ (el.parentElement).getBoundingClientRect();
          if (b.height < 20 || b.bottom > c.bottom + 0.5) out.push(`${name(el)} is ${b.height.toFixed(0)} px high in a card of ${c.height.toFixed(0)}`);
          if (el.scrollHeight > el.clientHeight + 1) out.push(`${name(el)} runs ${el.scrollHeight - el.clientHeight} px over its card`);
        }
        return { over: document.documentElement.scrollWidth - window.innerWidth, out, columns: getComputedStyle(/** @type {Element} */ (document.querySelector(`${composed} .kit-dash`))).gridTemplateColumns.split(' ').length };
      }, /** @type {const} */ ([TAGS, C]));
      assert.ok(r.over <= 0, `${width} px: ${r.over} px too wide`);
      assert.deepEqual(r.out, [], `${width} px`);
      // Two columns for every 360 px track.
      assert.equal(r.columns % 2, 0, `${width} px: ${r.columns} columns`);
      assert.deepEqual(problems, [], `${width} px`);
      await context.close();
    }
  });

  test('voltage and clock, and the run over time: read by the pointer and the arrow keys, one value alone from its line in the list', async () => {
    const { page, problems, context } = await h.page({ width: 1600, height: 1000 });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(READY);
    const chart = page.locator(`${L} cd-clock-chart[label="A search"]`);
    const plot = chart.locator('.kit-cc-plot');
    await plot.scrollIntoViewIfNeeded();
    // Even axes: each voltage and each clock as far from the next.
    const even = await chart.evaluate((c) => {
      const at = (/** @type {string} */ k) => [...c.querySelectorAll('.kit-cc-grid line')].filter((l) => l.getAttribute(`${k}1`) === l.getAttribute(`${k}2`)).map((l) => Number(l.getAttribute(`${k}1`)));
      const steps = (/** @type {number[]} */ v) => new Set(v.slice(1).map((x, i) => Math.round(Math.abs(x - v[i])))).size;
      return { x: at('x').length > 3 && steps(at('x')) <= 2, y: at('y').length > 2 && steps(at('y')) <= 2 };
    });
    assert.deepEqual(even, { x: true, y: true });
    // The value on the card now is left of stock at every clock they share: less voltage for the same speed.
    const left = await chart.evaluate((c) => {
      const marks = (/** @type {string} */ k) => [...c.querySelectorAll(`.kit-cc-group[data-look="${k}"] .kit-cc-m`)].map((m) => [m.getAttribute('cy'), Number(m.getAttribute('cx'))]);
      return marks('now').flatMap(([y, x]) => marks('stock').filter(([o]) => o === y).map(([, o]) => Number(o) - Number(x)));
    });
    assert.ok(left.length > 0 && left.every((d) => d > 40), JSON.stringify(left));

    // The arrow keys read each place; the tip says it too.
    await plot.focus();
    await page.keyboard.press('End');
    const said = async () => String(await plot.getAttribute('aria-valuetext')).replaceAll('\u00a0', ' ');
    assert.match(await said(), /^\+180 MHz, 2,\d{3} MHz at \d{3} mV, .*under load · up to \d\d °C$/);
    assert.match(String(await chart.locator('.kit-cc-tip').textContent()), /\+180\sMHz.*2,\d{3} MHz at/s);
    await page.keyboard.press('ArrowUp');
    assert.match(await said(), /^\+240 MHz, /, 'up and down go to the next value');
    await page.keyboard.press('Escape');
    assert.equal(await chart.locator('.kit-cc-tip').count(), 0);
    // The pointer, over the largest mark of stock.
    const spot = await chart.evaluate((c) => {
      const m = [...c.querySelectorAll('.kit-cc-group[data-look="stock"] .kit-cc-m')].sort((a, b) => Number(b.getAttribute('r')) - Number(a.getAttribute('r')))[0].getBoundingClientRect();
      return { x: m.x + m.width / 2, y: m.y + m.height / 2 };
    });
    await page.mouse.move(spot.x, spot.y);
    assert.match(String(await chart.locator('.kit-cc-tip').textContent()), /^\s*Stock2,\d{3} MHz at [\d,]+ mV/);
    // Pointing at a value in the list leaves it alone.
    await chart.locator('.kit-cc-list li[data-look="failed"]').hover();
    assert.deepEqual(await chart.evaluate((c) => [...c.querySelectorAll('.kit-cc-group')].filter((g) => !g.hasAttribute('data-dim')).map((g) => g.getAttribute('data-look'))), ['failed']);
    await page.mouse.move(0, 0);

    // Over time: one cursor through every chart, and what was on the card then.
    const run = page.locator(`${L} cd-run-charts [role="slider"]`);
    await run.focus();
    await page.keyboard.press('Home');
    await page.keyboard.press('PageUp');
    assert.match(String(await run.getAttribute('aria-valuetext')), /^Power \d+ W, Core clock 2,\d{3} MHz, GPU temperature \d+ °C, Highest pin \d\.\d A, 16 s · Stock · Heavy load · hot spot \d+ °C · VRAM \d+ °C$/);
    assert.equal(await run.locator('.kit-rc-cursor').count(), 4);
    await page.keyboard.press('Escape');
    assert.equal(await run.locator('.kit-rc-cursor').count(), 0);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
