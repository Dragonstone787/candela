// A controller's LED ports (editors/led-ports.js) and the picker beside them
// (editors/part-picker.js) in the whole website: the chain of each port and what
// can be done with a part of it, saved as `led_channels` with everything an entry
// had; Add with its search, limits and adapters; a universal part, its LEDs counted
// by lighting them, and the light put out however the form is left; ports the
// controller sizes itself; undo; and a part dragged to another place.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls } from './harness.js';
import { liveService, real, shows } from './site-service.js';
import { board, controller, portsService } from './ports-service.js';

const skip = await skipReason();
const enc = encodeURIComponent;
const FANS = { channels: [{ device: 'nct:sio', device_name: 'Super I/O', channel: 'fan2', name: 'CPU_OPT', rpm: 1210, has_rpm: true }], sensors: [], presets: [] };

/** Waits (here, not in the page) until `fn` is true. @param {() => boolean} fn @param {string} what */
async function soon(fn, what, timeout = 6000) {
  const t0 = Date.now();
  while (!fn() && Date.now() - t0 < timeout) await new Promise((ok) => setTimeout(ok, 40));
  assert.ok(fn(), what);
}

describe('LED ports', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /** The device's LED layout tab. @param {ReturnType<typeof controller>} dev @param {any} [opts] */
  async function open(dev, opts = {}) {
    const p = await h.page({ width: 1500, height: 950, api: portsService([dev], { '/api/fans': FANS }), ...opts });
    p.page.setDefaultTimeout(8000);
    await liveService(p.page);
    await p.page.goto(`${h.url}/#/devices/${enc(dev.id)}/layout`);
    await shows(p.page, 'devices');
    await p.page.locator('.lp-port').first().waitFor();
    const port = (/** @type {number} */ i) => p.page.locator(`.lp-port[data-port="${i}"]`);
    const add = (/** @type {number} */ i) => port(i).locator('.lp-add button').click();
    const sheet = p.page.locator('.pp-sheet > dialog');
    const tile = (/** @type {string} */ name) => sheet.locator('.pp-tile').filter({ has: p.page.locator('.pp-name', { hasText: new RegExp(`^${name}$`) }) });
    const foot = sheet.locator('.pp-foot');
    const sent = (/** @type {number} */ i) => dev.seen.puts.at(-1)?.channels[i].devices;
    const act = (/** @type {number} */ i, /** @type {string} */ name) => port(i).locator('.lp-acts').getByRole('button', { name }).click();
    return { ...p, port, add, sheet, tile, foot, sent, act };
  }
  const kind = (sheet, name) => sheet.locator('.pp-find .seg label', { hasText: name }).click();

  test('a part added from the sheet: its sizes, adapter and LEDs, saved, and undone', async () => {
    const dev = board();
    const { page, add, port, sheet, tile, foot, sent, problems, context } = await open(dev);
    assert.equal(await page.locator('.lay-zones .zl-row').count(), 1, 'Zones has only the board’s own LEDs');
    assert.match(await port(1).locator('.lp-meter').innerText(), /60 of 120 LEDs/);
    assert.equal(await port(1).locator('.lp-group svg').count(), 3, 'every fan is drawn');
    await add(0);
    assert.equal(await sheet.locator('h2').innerText(), 'Add to ARGB header 1');
    assert.ok(await foot.locator('.kit-btn.primary, button.primary').first().isDisabled(), 'nothing chosen yet');
    await tile('LL RGB').click();
    await foot.locator('.seg label', { hasText: '140' }).click();
    await foot.locator('.kit-number-step').last().click();
    assert.match(await foot.innerText(), /LL RGB 140/);
    assert.match(await foot.innerText(), /32 of 120 LEDs/);
    assert.match(await foot.innerText(), /Needs a Corsair RGB-to-ARGB adapter/);
    await foot.getByRole('button', { name: 'Add' }).click();
    await soon(() => dev.seen.puts.length > 0, 'the setup is saved');
    assert.deepEqual(sent(0), [{ component: 'corsair.rgb.ll_140', count: 2, leds: 16 }]);
    assert.deepEqual(sent(1), [{ component: 'lianli.sl_inf_120', count: 3, leds: 20 }], 'the others go back as they came');
    assert.ok(await sheet.isVisible(), 'the sheet stays for the next part');
    // The same again counts up.
    await tile('LL RGB').click();
    await foot.getByRole('button', { name: 'Add' }).click();
    await soon(() => sent(0)[0].count === 3, 'one more of the same');
    await page.locator('#toasts').getByRole('button', { name: 'Undo' }).last().click();
    await soon(() => sent(0)[0].count === 2, 'and back');
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('search: every kind, and what can’t go on a port with the reason', async () => {
    const { page, add, sheet, problems, context } = await open(board());
    await add(0);
    await sheet.locator('input[type="search"]').fill('ls100');
    await sheet.locator('.pp-tile', { hasText: 'LS100 strip' }).waitFor();
    await sheet.locator('input[type="search"]').fill('qx');
    const off = sheet.locator('.pp-tile.off');
    await off.waitFor();
    assert.match(await off.innerText(), /iCUE LINK QX RGB[\s\S]*Only works on an iCUE LINK hub/);
    assert.equal(await off.evaluate((e) => e.tagName), 'DIV', 'it can’t be chosen');
    await sheet.locator('input[type="search"]').fill('nothing like it');
    await sheet.getByRole('button', { name: 'Use a universal part' }).click();
    await sheet.locator('.pp-uni').waitFor();
    await kind(sheet, 'Fans');
    await sheet.locator('.pp-chip', { hasText: 'NZXT' }).click();
    assert.deepEqual(await sheet.locator('.pp-body h3, .pp section > h3').allInnerTexts(), ['NZXT']);
    await page.keyboard.press('Escape');
    await sheet.waitFor({ state: 'hidden' });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('over the port’s or the controller’s limit: Add says why; a count that doesn’t fit isn’t sent', async () => {
    const dev = board({ total: 130 });
    const { add, port, page, sheet, tile, foot, sent, problems, context } = await open(dev);
    await add(1);
    await tile('QL RGB').click();
    await foot.locator('.kit-number-step').last().click();
    assert.match(await foot.locator('.pp-say').innerText(), /^8 LEDs too many$/);
    assert.ok(await foot.getByRole('button', { name: 'Add' }).isDisabled());
    await foot.locator('.kit-number-step').first().click();
    assert.ok(await foot.getByRole('button', { name: 'Add' }).isEnabled());
    // 87 + 34 fits the total of 130; 51 more on header 1 doesn't.
    await sheet.getByRole('button', { name: 'Close' }).click();
    const more = port(1).locator('.lp-count .kit-number-step').last();
    for (let i = 0; i < 4; i++) await more.click();
    await port(1).getByText('Not saved: 20 LEDs too many').waitFor();
    await page.locator('.lp-top').getByText('Not saved: 37 LEDs too many in all').waitFor();
    await page.waitForTimeout(800);
    assert.equal(dev.seen.puts.length, 0, 'nothing over a limit is sent');
    const less = port(1).locator('.lp-count .kit-number-step').first();
    for (let i = 0; i < 2; i++) await less.click();
    await soon(() => dev.seen.puts.length > 0, 'it fits again');
    assert.equal(sent(1)[0].count, 5);
    assert.equal(await page.locator('.lp-over').count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('turn, mirror, order, the LED count, a fan header and remove; everything else of an entry goes back', async () => {
    const rear = { component: 'generic.universal', count: 2, leds: 15, turn: 180, universal: { kind: 'fan', size_mm: 140, shape: 'both', start_deg: 30, clockwise: false, name: 'Rear fan' } };
    const dev = board({ ports: [{ name: 'ARGB header 1', max: 240, devices: [{ component: 'lianli.al_120', count: 1, leds: 20 }, rear, { leds: 30 }] }] });
    const { page, port, act, sent, problems, context } = await open(dev);
    assert.equal(await port(0).locator('.lp-group').nth(1).getAttribute('aria-label'), '2 × Rear fan', 'a universal part has its name');
    await port(0).locator('.lp-edit .seg label', { hasText: '12' }).click();
    await soon(() => sent(0)?.[0].leds === 12, 'the other LED count');
    assert.deepEqual(sent(0)[1], rear);
    await act(0, 'Turn 90°');
    await act(0, 'Mirror');
    await soon(() => sent(0)[0].turn === 90 && sent(0)[0].mirror === true, 'turned and mirrored');
    await act(0, 'Further from the controller');
    await soon(() => sent(0)[1].component === 'lianli.al_120', 'moved along the chain');
    assert.deepEqual(sent(0), [rear, { component: 'lianli.al_120', count: 1, leds: 12, turn: 90, mirror: true }, { leds: 30 }]);
    // The fan header is in the menu, also by a right click.
    await port(0).locator('.lp-group').nth(1).click({ button: 'right' });
    await page.getByRole('menuitemradio', { name: /CPU_OPT/ }).click();
    await soon(() => sent(0)[1].fan === 'nct:sio/fan2', 'the fan header');
    // The plain run's number.
    await port(0).locator('.lp-group').nth(2).click();
    await port(0).locator('.lp-count input').fill('24');
    await port(0).locator('.lp-count input').press('Enter');
    await soon(() => sent(0)[2].leds === 24, 'the run’s LEDs');
    await act(0, 'Remove');
    await soon(() => sent(0).length === 2, 'removed');
    await page.keyboard.press('Control+z');
    await soon(() => sent(0).length === 3, 'and back');
    assert.deepEqual(sent(0)[2], { leds: 24 });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a part is dragged to another place; Escape leaves it where it was', async () => {
    const dev = board();
    dev.api[`/api/devices/${enc(dev.id)}/setup`]({ method: 'PUT', body: { channels: [{ devices: [{ component: 'corsair.rgb.ql_120', count: 1, leds: 34 }, { component: 'corsair.rs_120', count: 1, leds: 8 }, { leds: 10 }] }, { devices: [] }, { devices: [] }] } });
    const { page, port, sent, problems, context } = await open(dev);
    const drag = async (/** @type {boolean} */ drop) => {
      const a = await port(0).locator('.lp-group').nth(0).boundingBox(), b = await port(0).locator('.lp-group').nth(2).boundingBox();
      await page.mouse.move(a.x + a.width / 2, a.y + a.height / 2);
      await page.mouse.down();
      await page.mouse.move(b.x + b.width - 4, b.y + b.height / 2, { steps: 6 });
      await port(0).locator('.lp-group.after').waitFor();
      if (!drop) await page.keyboard.press('Escape');
      await page.mouse.up();
    };
    const n = dev.seen.puts.length;
    await drag(false);
    await page.waitForTimeout(700);
    assert.equal(dev.seen.puts.length, n);
    await drag(true);
    await soon(() => dev.seen.puts.length > n, 'the new order is saved');
    assert.deepEqual(sent(0).map((e) => e.component ?? e.leds), ['corsair.rs_120', 10, 'corsair.rgb.ql_120']);
    assert.equal(await port(0).locator('.lp-group').nth(2).getAttribute('aria-pressed'), 'true');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a universal part, its LEDs counted by lighting them after the ones before it', async () => {
    const dev = board();
    const { add, sheet, foot, sent, problems, context } = await open(dev);
    await add(1);
    await kind(sheet, 'Universal');
    await sheet.getByRole('button', { name: 'Find out' }).click();
    await soon(() => dev.seen.lights.length === 1, 'the light is on');
    assert.ok(await foot.getByRole('button', { name: 'Add' }).isDisabled(), 'not while counting');
    const more = sheet.locator('.pp-leds .kit-number-step').last();
    for (let i = 0; i < 4; i++) await more.click();
    await soon(() => dev.seen.lights.at(-1) === 65, 'the 60 before it, and 5');
    await sheet.getByRole('button', { name: 'All lit' }).click();
    await soon(() => dev.seen.lights.at(-1) === 'off', 'the light is out');
    await sheet.locator('.pp-shape[data-shape="both"]').click();
    await sheet.locator('.pp-uni .seg label', { hasText: 'Anticlockwise' }).click();
    // The first LED: a click at the right of the drawing.
    const box = await sheet.locator('.pp-uni-pic svg').boundingBox();
    await sheet.locator('.pp-uni-pic svg').click({ position: { x: box.width - 6, y: box.height / 2 } });
    await foot.getByRole('button', { name: 'Add' }).click();
    await soon(() => dev.seen.puts.length > 0, 'saved');
    assert.deepEqual(sent(1)[1], { component: 'generic.universal', count: 1, leds: 5, universal: { kind: 'fan', size_mm: 120, shape: 'both', start_deg: 90, clockwise: false } });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  /** Every way out of the form. @type {[string, (o: any) => Promise<unknown>][]} */
  const WAYS = [
    ['Cancel', ({ sheet }) => sheet.locator('.pp-leds').getByRole('button', { name: 'Cancel' }).click()],
    ['another kind', ({ sheet }) => kind(sheet, 'Strips')],
    ['Fan to Strip', ({ sheet }) => sheet.locator('.pp-uni .seg label', { hasText: 'Strip' }).click()],
    ['a search', ({ sheet }) => sheet.locator('input[type="search"]').fill('ql')],
    ['Escape', ({ page }) => page.keyboard.press('Escape')],
    ['the ×', ({ sheet }) => sheet.getByRole('button', { name: 'Close' }).click()],
    ['Add on another port', ({ add }) => add(2)],
    ['another tab', ({ page }) => page.getByRole('tab', { name: 'About' }).or(page.getByRole('link', { name: 'About', exact: true })).first().click()],
    ['another page', ({ page }) => page.evaluate(() => { location.hash = '#/profiles'; })],
    // What a page sends as it goes away (`keepalive`) goes on without it, but Playwright drops such a request
    // while it holds it for a route (any route holds every request a moment, which loses it on a busy PC): without
    // routes it goes to the server as to the service, and is looked for there.
    ['the page closed', async ({ page }) => { await page.unrouteAll({ behavior: 'wait' }); await page.goto('about:blank'); }],
  ];
  for (const [name, leave] of WAYS) {
    test(`the counting light goes out: ${name}`, async () => {
      const dev = board();
      const o = await open(dev);
      const from = h.requests.length;
      /** The light's calls: those the pretend service had, and an end that reached the server. */
      const lights = () => [...dev.seen.lights, ...h.requests.slice(from).filter((r) => r.method === 'DELETE' && r.path === `/api/devices/${dev.id}/ports/0/count`).map(() => 'off')];
      await o.add(0);
      await kind(o.sheet, 'Universal');
      await o.sheet.getByRole('button', { name: 'Find out' }).click();
      await soon(() => dev.seen.lights.length === 1, 'the light is on');
      await o.sheet.locator('.pp-lit', { hasText: '1 LED is lit' }).waitFor();
      assert.equal(await o.page.evaluate(() => document.activeElement?.getAttribute('role')), 'spinbutton', 'the focus is on the number');
      await leave(o);
      await soon(() => lights().at(-1) === 'off', 'the light is out');
      assert.equal(lights().filter((x) => x === 'off').length, 1);
      assert.equal(dev.seen.puts.length, 0, 'and nothing is saved');
      assert.deepEqual(real(o.problems), []);
      await o.context.close();
    });
  }

  test('Find out: only where the port can; a refusal is said', async () => {
    const dev = board({ ports: [{ name: 'A', max: 120 }, { name: 'B', max: 120, count: { can: false, max: 120, reason: 'It would be saved' } }] });
    dev.state.cantLight = 'The device is paused';
    const { add, sheet, context } = await open(dev);
    await add(1);
    await kind(sheet, 'Universal');
    await sheet.locator('.pp-leds').waitFor();
    assert.equal(await sheet.getByRole('button', { name: 'Find out' }).count(), 0);
    await add(0);
    await sheet.locator('h2', { hasText: 'Add to A' }).waitFor();
    await sheet.getByRole('button', { name: 'Find out' }).click();
    await sheet.locator('.pp-lit.warn', { hasText: 'The device is paused' }).waitFor();
    assert.ok(await sheet.getByRole('button', { name: 'All lit' }).isDisabled());
    await context.close();
  });

  test('a universal part on the chain is edited in the sheet', async () => {
    const dev = board({ ports: [{ name: 'A', max: 120, devices: [{ component: 'generic.universal', count: 2, leds: 9, mirror: true, universal: { kind: 'fan', size_mm: 120, shape: 'frame' } }] }] });
    const { page, port, sheet, foot, sent, context } = await open(dev);
    await port(0).locator('.lp-more button').first().click();
    await page.getByRole('menuitem', { name: 'Edit' }).click();
    assert.equal(await sheet.locator('h2').innerText(), 'Edit on A');
    await sheet.getByRole('textbox', { name: 'Name' }).fill('Top');
    await foot.getByRole('button', { name: 'Save' }).click();
    await soon(() => dev.seen.puts.length > 0, 'saved');
    assert.deepEqual(sent(0), [{ component: 'generic.universal', count: 2, leds: 9, mirror: true, universal: { kind: 'fan', size_mm: 120, shape: 'frame', name: 'Top' } }]);
    await sheet.waitFor({ state: 'hidden' });
    await context.close();
  });

  test('a port the controller sizes itself: its saved parts can be changed within its LEDs, not past them', async () => {
    const saved = [{ component: 'phanteks.m25_120', count: 2, leds: 12, fan: 'nct:sio/fan2' }, { leds: 6 }];
    const dev = controller({
      id: 'razer:argb', name: 'ARGB controller', vendor: 'Razer', driver: 'razer', plug: 'argb', detection: { reads: true, guided: false },
      ports: [{ name: 'Port 1', max: 36, fixed: true }, { name: 'Port 2', max: 40, fixed: true, devices: saved }, { name: 'Port 3', max: 0, fixed: true, devices: [] }],
    });
    const { page, port, add, act, sheet, tile, foot, sent, problems, context } = await open(dev);
    await page.locator('.lp-top').getByRole('button', { name: /Detect/ }).waitFor();
    assert.match(await port(0).innerText(), /Set by the controller[\s\S]*36 LEDs/);
    assert.equal(await port(0).locator('button.lp-group, .lp-edit').count(), 0, 'the controller’s own run isn’t a part');
    assert.ok(await port(2).locator('.lp-add button').isDisabled(), 'no LEDs, nothing to name');
    assert.equal(await port(1).locator('button.lp-group').count(), 2);
    assert.equal(await port(1).locator('span.lp-group').getAttribute('aria-label'), '10 LEDs left over');
    // The saved parts: turned, moved, and one removed.
    await act(1, 'Turn 90°');
    await soon(() => sent(1)?.[0].turn === 90, 'turned');
    assert.deepEqual(sent(1), [{ ...saved[0], turn: 90 }, { leds: 6 }]);
    await act(1, 'Further from the controller');
    await soon(() => sent(1)[0].leds === 6, 'moved');
    await port(1).locator('button.lp-group').first().click();
    await act(1, 'Remove');
    await soon(() => sent(1).length === 1, 'removed');
    assert.equal(await port(1).locator('span.lp-group').getAttribute('aria-label'), '16 LEDs left over');
    // A fourth of 12 is past the 40 it has: said, and not sent.
    const n = dev.seen.puts.length;
    const more = port(1).locator('.lp-count .kit-number-step').last();
    for (let i = 0; i < 2; i++) await more.click();
    await port(1).getByText('Not saved: 8 LEDs too many').waitFor();
    await page.waitForTimeout(800);
    assert.equal(dev.seen.puts.length, n);
    await port(1).locator('.lp-count .kit-number-step').first().click();
    await soon(() => sent(1)[0].count === 3, 'three fit');
    // A part on the bare port takes the place of the controller's run; there is no counting.
    await add(0);
    await kind(sheet, 'Universal');
    await sheet.locator('.pp-leds').waitFor();
    assert.equal(await sheet.getByRole('button', { name: 'Find out' }).count(), 0);
    await kind(sheet, 'Fans');
    await tile('RS ARGB').click();
    for (let i = 0; i < 4; i++) await foot.locator('.kit-number-step').last().click();
    assert.match(await foot.locator('.pp-say').innerText(), /^4 LEDs too many$/);
    assert.ok(await foot.getByRole('button', { name: 'Add' }).isDisabled());
    await foot.locator('.kit-number-step').first().click();
    await foot.getByRole('button', { name: 'Add' }).click();
    await soon(() => sent(0)?.length === 1, 'added');
    assert.deepEqual(sent(0), [{ component: 'corsair.rs_120', count: 4, leds: 8 }]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the current at white under each port: amber over its rating, and the switch that keeps it within', async () => {
    const dev = board({ ports: [
      { name: 'ARGB header 1', max: 240, rated: 3000, devices: [{ leds: 100 }] },
      { name: 'ARGB header 2', max: 120, rated: 3000, devices: [{ leds: 20 }] },
      { name: 'ARGB header 3', max: 120, devices: [{ leds: 27 }] },
    ] });
    const { port, problems, context } = await open(dev);
    const line = (/** @type {number} */ i) => port(i).locator('.lp-amps');
    assert.equal((await line(0).locator('.tnum').innerText()).trim(), 'About 5.0 of 3 A at white');
    assert.match(await line(0).getAttribute('class') ?? '', /\bover\b/, 'over its rating: amber');
    assert.equal((await line(1).locator('.tnum').innerText()).trim(), 'About 1.0 of 3 A at white');
    assert.doesNotMatch(await line(1).getAttribute('class') ?? '', /\bover\b/);
    // No rating known: the estimate alone, and nothing to keep within.
    assert.equal((await line(2).locator('.tnum').innerText()).trim(), 'About 1.4 A at white');
    assert.equal(await line(2).locator('cd-switch').count(), 0);
    // Off by default; on, it is saved with the port.
    const sw = line(0).locator('cd-switch input');
    assert.equal(await sw.isChecked(), false);
    await line(0).locator('cd-switch').getByText('Keep within 3 A').click();
    await soon(() => dev.seen.puts.length > 0, 'saved');
    assert.equal(dev.seen.puts.at(-1).channels[0].keep_within, true);
    assert.equal(dev.seen.puts.at(-1).channels[1].keep_within, undefined);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a save the service refuses says why', async () => {
    const dev = board();
    dev.state.refuse = 'The device is busy';
    const { page, act, context } = await open(dev);
    await act(1, 'Mirror');
    await page.locator('.lp-note', { hasText: 'The device is busy' }).waitFor();
    await context.close();
  });

  test('a menu and the help opened from the sheet stand above it, beside the page and over it', async () => {
    for (const width of [1500, 1100]) {
      const { page, add, sheet, tile, foot, context } = await open(board(), { width });
      await add(0);
      await tile('UNI FAN SL-INF').click();
      await foot.locator('cd-help button').first().click();
      await page.locator('.pop.tip').waitFor();
      const onTop = (/** @type {string} */ sel) => page.locator(sel).last().evaluate((e) => { const r = e.getBoundingClientRect(); return e.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)); });
      assert.ok(await onTop('.pop.tip'), `the help, ${width} px`);
      await page.keyboard.press('Escape');
      await page.locator('.pop.tip').waitFor({ state: 'detached' });
      assert.ok(await sheet.isVisible(), 'Escape closes only the help');
      // The older menus and pickers (ui.js), from a button in the sheet.
      await page.evaluate(async () => {
        const { openMenu } = await import('/js/ui.js');
        openMenu(document.querySelector('.pp-foot button'), [{ label: 'One', run() {} }, { label: 'Two', run() {} }]);
      });
      await page.locator('.pop').waitFor();
      assert.ok(await onTop('.pop'), `a menu, ${width} px`);
      await context.close();
    }
  });

  test('on a phone: the sheet is modal, the menu has what to do, nothing wider than the screen', async () => {
    const dev = board();
    const { page, port, add, sheet, tile, foot, sent, context } = await open(dev, { width: 390, height: 844, touch: true });
    assert.ok(!(await port(1).locator('.lp-acts').isVisible()));
    await port(1).locator('.lp-more button').first().click();
    await page.getByRole('menuitem', { name: 'Turn 90°' }).click();
    await soon(() => sent(1)?.[0].turn === 90, 'turned from the menu');
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    await add(0);
    assert.ok(await sheet.evaluate((d) => d.matches(':modal')));
    await tile('LL RGB').click();
    await foot.getByRole('button', { name: 'Add' }).click();
    await soon(() => sent(0)?.length === 1, 'added');
    await context.close();
  });
});
