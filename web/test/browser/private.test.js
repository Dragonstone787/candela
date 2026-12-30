// Text that shouldn't be read off a shared screen (kit/secret.js, `private` on
// <cd-input>): hidden behind a random stand-in until a click, with
// nothing of it in the page; and the pages with such text: a data source's push
// address and token, a device's About, and the name of the machine controlled.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { open as openKit, skipReason, start, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

/** The markup under `sel`, less Lit's comments: what a text, a title or a name there would show up in. @param {import('playwright-core').Page} page @param {string} sel */
const markup = (page, sel) => page.locator(sel).first().evaluate((el) => el.outerHTML.replace(/<!--.*?-->/gs, ''));

describe('private text in the kit', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  /** @type {Awaited<ReturnType<typeof h.page>>} */
  let p;
  before(async () => {
    h = await start();
    p = await h.page({ width: 900, height: 700 });
    await openKit(p.page, h.url, '#/kit', 'cd-secret');
    await p.page.evaluate(() => {
      const box = document.createElement('div');
      box.id = 'try';
      box.style.cssText = 'position:fixed;inset:0;z-index:9;background:var(--bg);padding:20px';
      document.body.append(box);
    });
  });
  after(async () => {
    assert.deepEqual(p?.problems, []);
    await h?.close();
  });

  /** One element of the kit alone on the page, with these properties. @param {string} tag @param {Record<string, unknown>} props */
  const put = (tag, props) => p.page.evaluate(async ([name, all]) => {
    const el = Object.assign(document.createElement(name), all);
    const other = Object.assign(document.createElement('button'), { id: 'other', textContent: 'Other' });
    /** @type {HTMLElement} */ (document.querySelector('#try')).replaceChildren(el, other);
    await (/** @type {any} */ (el)).updateComplete;
  }, /** @type {[string, any]} */ ([tag, props]));

  test('<cd-secret>: a stand-in as long as the text until a click or Enter, hidden again by another', async () => {
    const { page } = p;
    await put('cd-secret', { label: 'Pairing code', value: '48-2913' });
    const btn = page.locator('#try [data-part=secret]');
    assert.doesNotMatch(await markup(page, '#try'), /48-2913|2913/);
    assert.equal(await btn.getAttribute('aria-label'), 'Pairing code, hidden');
    assert.equal(await btn.getAttribute('title'), 'Click to show');
    const drawn = await btn.locator('.kit-blur').textContent();
    assert.match(String(drawn), /^[a-z0-9]{2}-[a-z0-9]{4}$/i, 'as long, its separators kept');
    assert.equal(await btn.locator('.kit-blur').evaluate((el) => `${getComputedStyle(el).filter} ${getComputedStyle(el).userSelect}`), 'blur(4px) none');
    // Drawn again, it is the same stand-in.
    await page.evaluate(() => /** @type {any} */ (document.querySelector('#try cd-secret')).requestUpdate());
    assert.equal(await btn.locator('.kit-blur').textContent(), drawn);
    await btn.click();
    assert.equal(await btn.innerText(), '48-2913');
    assert.equal(await btn.getAttribute('title'), 'Click to hide');
    await btn.click();
    assert.doesNotMatch(await markup(page, '#try'), /2913/);
    await btn.press('Enter');
    assert.equal(await btn.innerText(), '48-2913');
    // A new value is hidden again.
    await page.evaluate(() => { /** @type {any} */ (document.querySelector('#try cd-secret')).value = '771204'; });
    await until(page, () => !!document.querySelector('#try .kit-blur'));
    assert.doesNotMatch(await markup(page, '#try'), /771204|2913/);
  });

  test('<cd-secret parts>: only the private parts, each by itself', async () => {
    const { page } = p;
    await put('cd-secret', { parts: true, value: 'No answer from 192.168.1.20:1883, see C:\\Users\\joe\\candela.log; 127.0.0.1 answers' });
    assert.match(String(await page.locator('#try cd-secret').textContent()), /^No answer from \S+:1883, see C:\\Users\\\w{3}\\candela\.log; 127\.0\.0\.1 answers$/);
    assert.doesNotMatch(await markup(page, '#try'), /192\.168|joe/);
    await page.getByRole('button', { name: 'User name, hidden' }).last().click();
    assert.match(await markup(page, '#try'), /joe/);
    assert.doesNotMatch(await markup(page, '#try'), /192\.168/);
  });

  test('<cd-input private>: the focus doesn’t show it, a click or typing does, leaving hides it', async () => {
    const { page } = p;
    await put('cd-input', { label: 'Broker', private: true, value: '192.168.1.40' });
    const input = page.locator('#try input');
    const hidden = () => page.evaluate(() => {
      const i = /** @type {HTMLElement} */ (document.querySelector('#try input'));
      return { opacity: getComputedStyle(i).opacity, over: !!document.querySelector('#try .kit-private-text') };
    });
    const HIDDEN = { opacity: '0', over: true };
    const SHOWN = { opacity: '1', over: false };
    assert.deepEqual(await hidden(), HIDDEN);
    assert.doesNotMatch(await markup(page, '#try'), /192\.168/);
    assert.equal(await input.getAttribute('title'), 'Click to show');
    // The stand-in lies over the field's own text, inside its box.
    const at = await page.evaluate(() => {
      const r = (/** @type {string} */ s) => /** @type {Element} */ (document.querySelector(s)).getBoundingClientRect();
      const [box, over] = [r('#try .kit-box'), r('#try .kit-private-text')];
      return over.left >= box.left && over.right <= box.right && over.top >= box.top && over.bottom <= box.bottom;
    });
    assert.equal(at, true);

    // Focus by code or Tab, and a selection: still hidden.
    await input.focus();
    await page.keyboard.press('Control+a');
    assert.deepEqual(await hidden(), HIDDEN);
    await page.locator('#other').focus();
    await page.keyboard.press('Shift+Tab');
    assert.equal(await input.evaluate((i) => i === document.activeElement), true);
    assert.deepEqual(await hidden(), HIDDEN);

    // A click shows it with the cursor in it; leaving hides it.
    await input.click();
    await until(page, () => !document.querySelector('#try .kit-private-text'));
    assert.deepEqual(await hidden(), SHOWN);
    assert.equal(await input.evaluate((i) => i === document.activeElement), true);
    await page.locator('#other').click();
    await until(page, () => !!document.querySelector('#try .kit-private-text'));
    assert.deepEqual(await hidden(), HIDDEN);

    // Typing shows it too, and what is typed counts.
    await input.focus();
    await page.keyboard.press('End');
    await page.keyboard.type('9');
    await until(page, () => !document.querySelector('#try .kit-private-text'));
    assert.equal(await input.inputValue(), '192.168.1.409');

    // Leaving the window hides it, and so does turning the field off.
    await page.evaluate(() => { document.querySelector('#try input')?.dispatchEvent(new FocusEvent('blur')); });
    await until(page, () => !!document.querySelector('#try .kit-private-text'));
    await put('cd-input', { label: 'Broker', private: true, value: '192.168.1.40', disabled: true });
    assert.deepEqual(await hidden(), HIDDEN);
    await page.locator('#try .kit-box').click({ force: true });
    assert.deepEqual(await hidden(), HIDDEN);

    // Empty: the placeholder; "parts": only text with something private in it.
    await put('cd-input', { label: 'Broker', private: true, value: '', placeholder: 'homeassistant.local' });
    assert.deepEqual(await hidden(), SHOWN);
    await put('cd-input', { label: 'File', private: 'parts', value: 'D:\\Games\\log.txt' });
    assert.deepEqual(await hidden(), SHOWN);
    await put('cd-input', { label: 'File', private: 'parts', value: 'C:\\Users\\joe\\log.txt' });
    assert.deepEqual(await hidden(), HIDDEN);
  });
});

describe('private text on the pages', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  const TOKEN = 'k7Qw92LmXz41';

  /** The service with one data source of the user's that a game pushes to; what the page saved in `puts`. */
  function pushes() {
    /** @type {any[]} */
    const puts = [];
    const file = 'C:\\Users\\joe\\AppData\\Roaming\\Candela\\adapters\\mygame.json';
    const game = { id: 'mygame', name: 'My game', source: 'adapter', installed: true, enabled: true, needs_setup: false, process: 'game.exe', steam_app: null, icon: null, cover: null, hero: null, logo: null };
    const api = pretend({
      '/api/games/catalog': { games: [game] },
      '/api/games': { games: [], recent_events: [] },
      '/api/adapters/templates': { templates: [] },
      '/api/adapters': { enabled: true, dir: 'C:\\Users\\joe\\AppData\\Roaming\\Candela\\adapters', adapters: [{
        id: 'mygame', name: 'My game', kind: 'http_push', builtin: false, file, error: null, push_url: '/api/adapters/mygame/push', push_token: TOKEN,
        diagnostics: { last_data_age_s: 3, restarts: 0, last_error: 'refused a push from 192.168.1.77', log: [`push from 192.168.1.77 with ${TOKEN}`] },
      }] },
      '/api/adapters/mygame': (/** @type {{ method: string, body: any }} */ { method, body }) => {
        if (method === 'PUT') { puts.push(body); return { ok: true }; }
        return { file, definition: { id: 'mygame', name: 'My game', type: 'http_push', token: TOKEN, signals: [], events: [] } };
      },
    });
    return { api, puts };
  }

  test('a data source a game pushes to: its address and token hidden, copied whole; the editor’s JSON covered until a click', async () => {
    const { api, puts } = pushes();
    const { page, problems, context } = await h.page({ width: 1440, height: 1000, scheme: 'dark', api });
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await liveService(page);
    await page.goto(`${h.url}/#/games/mygame`);
    await shows(page, 'games');
    await page.waitForSelector('.ds-panel .ds-push cd-secret', { timeout: 8000 });
    assert.doesNotMatch(await markup(page, '#main'), new RegExp(`${TOKEN}|192\\.168|joe`));
    await page.locator('.ds-push .push-url').first().getByRole('button', { name: 'Copy' }).click();
    assert.match(await page.evaluate(() => navigator.clipboard.readText()), new RegExp(`/api/adapters/mygame/push.*${TOKEN}`));
    await page.locator('.ad-token [data-part=secret]').click();
    assert.equal(await page.locator('.ad-token').innerText(), TOKEN);
    await page.locator('.ad-token [data-part=secret]').click();

    await page.getByRole('button', { name: /Edit/ }).first().click();
    const ta = page.locator('.ad-editor textarea');
    await ta.waitFor();
    assert.doesNotMatch(await markup(page, '.ad-editor'), new RegExp(`${TOKEN}|joe`));
    const covered = () => page.evaluate(() => !(/** @type {HTMLElement} */ (document.querySelector('.code-veil'))).hidden
      && getComputedStyle(/** @type {Element} */ (document.querySelector('.ad-editor textarea'))).opacity === '0');
    assert.equal(await covered(), true);
    assert.equal(await page.locator('.code-veil .kit-blur').count(), 1, 'only the token');
    // A quote missing after an edit: neither the covered text nor the error gives it away.
    const area = page.locator('.ad-editor textarea');
    const valid = await area.inputValue();
    for (const broken of [valid.replace(`"${TOKEN}"`, TOKEN), valid.replace(`"${TOKEN}"`, `"${TOKEN}`), valid.replace(`"token": "${TOKEN}"`, `token '${TOKEN}'`)]) {
      await area.fill(broken);
      await area.blur();
      const said = await page.locator('.ad-editor .code-veil, .ad-editor .code-status').allInnerTexts();
      assert.equal(said.some((s) => s.includes(TOKEN.slice(0, 5))), false, said.join('\n'));
    }
    await area.fill(valid);
    await area.blur();
    await ta.focus();
    assert.equal(await covered(), true);
    await ta.click();
    assert.equal(await covered(), false);
    await ta.fill((await ta.inputValue()).replace('"My game"', '"My other game"'));
    await page.keyboard.press('Control+s');
    await until(page, () => !document.querySelector('.ad-editor'));
    assert.equal(puts[0]?.name, 'My other game');
    assert.equal(puts[0]?.token, TOKEN);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a light on the network: its About hides the address and the serial number, within the id too', async () => {
    const id = 'wled:a4cf12dead01';
    const light = {
      id, name: 'Shelf', source: 'network', linked: true, enabled: true, in_engine: true, held: false, paused: false, reactions: true,
      info: { id, kind: 'strip', name: 'Shelf', driver: 'wled', vendor: 'WLED', product: 'WLED', location: '192.168.1.50', firmware: '0.14.0', serial: 'a4cf12dead01' },
      calibration: { brightness: 1, balance: [1, 1, 1] }, output: { dither: false, gamma: 'srgb' },
      capabilities: { output: { type: 'live', max_fps: 60 }, notes: ['WLED at 192.168.1.50 limits its own brightness.'] }, options: [], parts: [], rows: [], fan_channels: [],
      status: { state: 'running', health: 'connected', error: null, fps_avg: 60 },
      zones: [{ name: 'All', led_count: 4, layout: { points: [[0.1, 0.5], [0.4, 0.5], [0.6, 0.5], [0.9, 0.5]] } }],
    };
    const api = pretend({
      '/api/devices': [light], '/api/layout': { canvas: [100, 100], devices: [{ id, led_start: 0 }] },
      '/api/effects': { effects: [], blend_modes: ['normal'], palettes: [], reactions: [] },
      '/api/signals': { catalog: [], sensors: [], signals: {} }, '/api/scene': { layers: [], reactions: [], devices: {} },
    });
    const { page, problems, context } = await h.page({ width: 1440, height: 1000, scheme: 'dark', api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(id)}/about`);
    await shows(page, 'devices');
    await page.waitForSelector('cd-device-about [data-part=secret]', { timeout: 8000 });
    // The address bar and the links to it keep the id: only what is drawn or said counts.
    const said = () => page.evaluate(() => {
      const el = /** @type {HTMLElement} */ (document.querySelector('cd-device-about'));
      return [el.textContent, ...[...el.querySelectorAll('*')].flatMap((x) => ['title', 'aria-label', 'data-tip'].map((a) => x.getAttribute(a) ?? ''))].join('\n');
    });
    assert.doesNotMatch(await said(), /192\.168|dead01/);
    assert.match(await said(), /0\.14\.0/, 'the version stays');
    await page.locator('cd-device-about summary').click();
    await page.locator('cd-device-about').getByRole('button', { name: 'Serial, hidden' }).click();
    assert.match(await said(), /dead01/);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('another computer reached at an IP address is called Remote; its address shows nowhere', async () => {
    const { page, context } = await h.page({ width: 1280, height: 800, api: pretend({ '/api/status': { this_pc: false, version: '0.1.19', platform: 'windows' } }) });
    await liveService(page);
    // The page as if from there: this server's files under that address.
    await page.route((u) => u.hostname === '192.168.1.20' && !u.pathname.startsWith('/api/'), async (route) => {
      const u = new URL(route.request().url());
      // Not `context.request`: its answers are gone once the context closes, with files still on their way.
      const file = await fetch(`${h.url}${u.pathname}`);
      await route.fulfill({ status: file.status, contentType: file.headers.get('content-type') ?? undefined, body: Buffer.from(await file.arrayBuffer()) });
    });
    await page.goto('http://192.168.1.20:7733/#/cooling');
    const machine = page.locator('cd-nav [data-part="machine"]');
    await machine.waitFor();
    assert.equal((await machine.innerText()).trim(), 'Remote');
    assert.doesNotMatch(await page.evaluate(() => [...document.querySelectorAll('body *')].flatMap((x) => [x.children.length ? '' : x.textContent, x.getAttribute('title'), x.getAttribute('aria-label'), x.getAttribute('data-tip')]).join('\n')), /192\.168/);
    await context.close();
  });
});
