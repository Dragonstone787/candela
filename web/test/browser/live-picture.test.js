// What a screen shows, as the website shows it (js/live-picture.js): on a canvas
// that holds one picture, however many come. In a dashboard window's page, on a
// screen's card, in its designer and on its device's drawing: no blob address and
// no decoded picture is left behind, a broken picture leaves the last one there
// and is fetched again, screen readers hear what it is, and a picture shown much
// smaller than it is stays smooth.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { crc32, deflateSync } from 'node:zlib';
import { skipReason, start, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

/** A PNG of `w` × `h`, each pixel's colour from `at`. @param {number} w @param {number} h @param {(x: number, y: number) => number[]} at */
function png(w, h, at) {
  const rows = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y += 1) for (let x = 0; x < w; x += 1) rows.set(at(x, y), y * (w * 3 + 1) + 1 + x * 3);
  /** @param {string} type @param {Buffer} data */
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const [size, sum] = [Buffer.alloc(4), Buffer.alloc(4)];
    size.writeUInt32BE(data.length);
    sum.writeUInt32BE(crc32(body));
    return Buffer.concat([size, body, sum]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(w, 0);
  head.writeUInt32BE(h, 4);
  head.set([8, 2, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', head), chunk('IDAT', deflateSync(rows)), chunk('IEND', Buffer.alloc(0))]);
}

/** One colour all over. @param {number} w @param {number} h @param {number[]} rgb */
const plain = (w, h, rgb) => png(w, h, () => rgb);

const WINDOW = {
  id: 'window:1', name: 'Side panel', source: 'window', enabled: true, device: null, device_off: false, experimental: false,
  info: { name: 'Side panel', vendor: 'Candela', width: 480, height: 120 }, capabilities: { live: { default_fps: 30 } },
  status: { state: 'running', preview: true, fps: 30 }, settings: { mode: 'dashboard', fps: 30, layout: { elements: [] } }, modes: ['dashboard'], default_mode: 'dashboard',
};
const AIO = {
  id: 'virtual:aio', name: 'Galahad II', linked: true, enabled: true, in_engine: true, held: false, paused: false, reactions: true,
  info: { id: 'virtual:aio', kind: 'cooler', name: 'Galahad II', driver: 'virtual', vendor: 'Candela', product: 'virtual.cooler', location: 'memory', firmware: null, serial: null },
  calibration: { brightness: 1, balance: [1, 1, 1] }, output: { dither: false, gamma: 'srgb' },
  capabilities: { output: { type: 'live', max_fps: 60 }, notes: [] }, options: [], parts: [], rows: [], fan_channels: [],
  status: { state: 'running', health: 'connected', error: null, fps_avg: 60 },
  zones: [{ name: 'All', led_count: 24, layout: { points: Array.from({ length: 24 }, (_, k) => [(k + 0.5) / 24, 0.5]) } }],
};
const AIO_SCREEN = { ...WINDOW, id: 'virtual_lcd:aio', name: 'Virtual AIO screen', source: 'virtual', info: { ...WINDOW.info, name: 'Virtual AIO screen', width: 480, height: 480, round: true } };
/** Its drawing: a pump head with a round screen inside a ring of LEDs. */
const DRAWING = {
  size_mm: [100, 100], exact: true, zones: [{ name: 'All', start: 0, count: 24 }], screen: { lcd: AIO_SCREEN.id, rect_mm: [20, 20, 60, 60], round: true },
  paths: [{ role: 'body', lod: 1, d: 'M0 0h100v100h-100Z' }, { role: 'screen', lod: 1, d: 'M20 50a30 30 0 1 0 60 0a30 30 0 1 0 -60 0Z' }],
  leds: Array.from({ length: 24 }, (_, k) => ({ x: 50 + 40 * Math.cos(k * Math.PI / 12), y: 50 + 40 * Math.sin(k * Math.PI / 12), w: 4, h: 4 })),
};

/** Counts in the page what a picture could leave behind: blob addresses, and decoded pictures nobody closed or handed to a canvas. */
function count() {
  const seen = { addresses: 0, decoded: 0, open: 0, shown: 0 };
  /** @type {any} */ (window).seen = seen;
  const { createObjectURL } = URL;
  URL.createObjectURL = (/** @type {any} */ b) => { seen.addresses += 1; return createObjectURL.call(URL, b); };
  const decode = window.createImageBitmap.bind(window);
  const gone = new WeakSet();
  /** @param {ImageBitmap | null} b */
  const let_go = (b) => { if (b && !gone.has(b)) { gone.add(b); seen.open -= 1; } };
  /** @type {any} */ (window).createImageBitmap = async (/** @type {any[]} */ ...a) => {
    const b = await /** @type {any} */ (decode)(...a);
    seen.decoded += 1;
    seen.open += 1;
    return b;
  };
  const { close } = ImageBitmap.prototype;
  ImageBitmap.prototype.close = function closed() { let_go(this); close.call(this); };
  const put = ImageBitmapRenderingContext.prototype.transferFromImageBitmap;
  ImageBitmapRenderingContext.prototype.transferFromImageBitmap = function took(b) { put.call(this, b); let_go(b); if (b) seen.shown += 1; };
}

/** The colour in the middle of a canvas, and its size. @param {import('playwright-core').Page} page @param {string} sel */
const middle = (page, sel) => page.evaluate((s) => {
  const el = /** @type {HTMLCanvasElement} */ (document.querySelector(s));
  const c = document.createElement('canvas');
  [c.width, c.height] = [el.width, el.height];
  const ctx = /** @type {CanvasRenderingContext2D} */ (c.getContext('2d'));
  ctx.drawImage(el, 0, 0);
  return { rgb: [...ctx.getImageData(el.width >> 1, el.height >> 1, 1, 1).data].slice(0, 3), size: [el.width, el.height], hidden: el.hidden };
}, sel);

/** Waits until a canvas shows a colour. @param {import('playwright-core').Page} page @param {string} sel @param {number[]} rgb */
async function untilColour(page, sel, rgb) {
  const end = Date.now() + 8000;
  for (;;) {
    const now = await middle(page, sel).catch(() => null);
    if (now && !now.hidden && String(now.rgb) === String(rgb)) return now;
    if (Date.now() > end) assert.fail(`${sel} shows ${JSON.stringify(now)}, not ${rgb}`);
    await page.waitForTimeout(30);
  }
}

describe('a screen’s picture', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /**
   * A page whose pretend service gives a new picture each time (`next(n)` makes
   * the n-th: a body, or a status), with the page's counts.
   * @param {(n: number) => Buffer | number} next @param {any} [opts]
   */
  async function screenPage(next, opts = {}) {
    const api = pretend({
      '/api/devices': [AIO], '/api/lcds': [WINDOW, AIO_SCREEN],
      '/api/layout': { canvas: [100, 100], devices: [{ id: AIO.id, led_start: 0 }] },
      '/api/signals': { catalog: [], sensors: [], signals: {} },
      '/api/scene': { layers: [], reactions: [], devices: {} },
      [`/api/devices/${encodeURIComponent(AIO.id)}/scene`]: { linked: true, scene: null },
      [`/api/devices/${encodeURIComponent(AIO.id)}/drawing`]: DRAWING,
      [`/api/lcds/${encodeURIComponent(WINDOW.id)}`]: WINDOW,
    });
    const made = await h.page({ ...opts, api });
    const asked = { n: 0, tags: /** @type {(string | undefined)[]} */ ([]) };
    await made.page.addInitScript(count);
    await made.page.route('**/api/lcds/*/preview', async (route) => {
      const answer = next(asked.n);
      asked.tags.push(route.request().headers()['if-none-match']);
      asked.n += 1;
      if (typeof answer === 'number') await route.fulfill({ status: answer, body: '' });
      else await route.fulfill({ status: 200, contentType: 'image/jpeg', headers: { ETag: `"${asked.n}"`, 'Cache-Control': 'no-cache' }, body: answer });
    });
    await liveService(made.page);
    /** @returns {Promise<{ addresses: number, decoded: number, open: number, shown: number }>} */
    const seen = () => made.page.evaluate(() => ({ .../** @type {any} */ (window).seen }));
    return { ...made, asked, seen };
  }

  test('a dashboard window: a hundred pictures leave nothing behind; its name is read out', async () => {
    const kinds = [plain(480, 120, [200, 0, 0]), plain(480, 120, [0, 0, 200])];
    let last = false;
    const { page, context, problems, seen } = await screenPage((n) => (last ? plain(480, 120, [0, 200, 0]) : kinds[n % 2]), { width: 480, height: 120 });
    await page.goto(`${h.url}/#/screen/window%3A1`);
    await until(page, () => /** @type {any} */ (window).seen.shown >= 100, undefined, 20000);
    last = true;
    const now = await untilColour(page, '.sw-pic', [0, 200, 0]);
    assert.deepEqual(now.size, [480, 120], 'pixel for pixel in a window of its size');
    const s = await seen();
    assert.equal(s.addresses, 0, 'no blob address is made');
    assert.ok(s.open <= 1, `${s.open} of ${s.decoded} decoded pictures are still open (at most the one coming)`);
    assert.equal(await page.getByRole('img', { name: 'Side panel' }).count(), 1);
    assert.equal(await page.evaluate(() => getComputedStyle(/** @type {Element} */ (document.querySelector('.sw-pic'))).objectFit), 'contain');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a broken picture leaves the last one there and is fetched again; a screen turned off shows none', async () => {
    let answer = /** @type {Buffer | number} */ (plain(480, 120, [200, 0, 0]));
    const { page, context, asked, seen } = await screenPage(() => answer, { width: 480, height: 120 });
    await page.goto(`${h.url}/#/screen/window%3A1`);
    await untilColour(page, '.sw-pic', [200, 0, 0]);
    answer = Buffer.from('not a picture');
    const from = asked.n + 1;
    while (asked.n < from + 6) await page.waitForTimeout(20);
    assert.deepEqual((await middle(page, '.sw-pic')).rgb, [200, 0, 0], 'the last picture stays');
    assert.deepEqual(asked.tags.slice(from + 1), asked.tags.slice(from + 1).map(() => undefined), 'a broken one isn’t taken for the one on show');
    answer = 204;
    await until(page, () => /** @type {HTMLElement} */ (document.querySelector('.sw-pic')).hidden);
    assert.match(await page.locator('.sw-note').innerText(), /^Nothing to show/);
    answer = plain(480, 120, [0, 200, 0]);
    await untilColour(page, '.sw-pic', [0, 200, 0]);
    assert.ok((await seen()).open <= 1);
    await context.close();
  });

  test('a picture shown much smaller than it is stays smooth, and is fitted again when the window grows', async () => {
    // Black and white columns, one pixel each: smoothed they are grey.
    const lines = png(1920, 480, (x) => (x % 2 ? [255, 255, 255] : [0, 0, 0]));
    let n = 0;
    const { page, context } = await screenPage(() => { n += 1; return n === 1 ? lines : 304; }, { width: 240, height: 300 });
    await page.goto(`${h.url}/#/screen/window%3A1`);
    await until(page, () => !(/** @type {HTMLElement | null} */ (document.querySelector('.sw-pic'))?.hidden ?? true));
    const small = await middle(page, '.sw-pic');
    assert.deepEqual(small.size, [480, 120], 'twice as large as it shows, whole in the window');
    assert.ok(small.rgb.every((v) => v > 90 && v < 200), `grey, not a line of it: ${small.rgb}`);
    await page.setViewportSize({ width: 1920, height: 1000 });
    await until(page, () => /** @type {HTMLCanvasElement} */ (document.querySelector('.sw-pic')).width === 1920);
    await context.close();
  });

  test('a screen’s card, its designer and its device’s drawing: the same', async () => {
    const kinds = [plain(480, 480, [200, 0, 0]), plain(480, 480, [0, 0, 200])];
    let last = false;
    const { page, context, problems, seen } = await screenPage((n) => (last ? plain(480, 480, [0, 200, 0]) : kinds[n % 2]), { width: 1440, height: 2400 });
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(WINDOW.id)}/screen`);
    await shows(page, 'devices');
    const card = '.lcd-card[data-lcd="window:1"]';
    await page.waitForSelector(`${card} .lcd-screen canvas:not([hidden])`);
    assert.equal(await page.locator(`${card} .lcd-screen`).getByRole('img', { name: 'Side panel' }).count(), 1);
    // The designer shows the card's picture when asked to (which is fetched while the card's is in view).
    await page.locator('[data-role="dz-live"]').check();
    await page.waitForSelector('.dz-live:not([hidden])', { state: 'attached' });
    await until(page, () => /** @type {any} */ (window).seen.shown >= 60, undefined, 20000);
    last = true;
    await untilColour(page, `${card} .lcd-screen canvas`, [0, 200, 0]);
    await untilColour(page, '.dz-live', [0, 200, 0]);
    let s = await seen();
    assert.equal(s.addresses, 0);
    assert.ok(s.open <= 2, `${s.open} of ${s.decoded} still open`);
    await page.locator('[data-role="dz-live"]').uncheck();
    await page.waitForSelector('.dz-live[hidden]', { state: 'attached' });

    // The cooler's drawing, with the picture in its screen.
    await page.evaluate((id) => { location.hash = `#/devices/${encodeURIComponent(id)}/lighting`; }, AIO.id);
    await page.waitForSelector('.plate-lcd:not([hidden])', { timeout: 8000 });
    await untilColour(page, '.plate-lcd', [0, 200, 0]);
    const over = await page.evaluate(() => {
      const box = (/** @type {Element | null} */ el) => /** @type {Element} */ (el).getBoundingClientRect();
      const pic = /** @type {Element} */ (document.querySelector('.plate-lcd'));
      const [a, b] = [box(pic), box(/** @type {Element} */ (pic.closest('.plate')).querySelector('.p-screen'))];
      return [a.left - b.left, a.top - b.top, a.right - b.right, a.bottom - b.bottom].map((v) => Math.abs(v));
    });
    assert.ok(over.every((v) => v < 2), `the picture lies on the drawing’s screen: off by ${over}`);
    s = await seen();
    assert.equal(s.addresses, 0);
    assert.ok(s.open <= 2, `${s.open} of ${s.decoded} still open`);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
