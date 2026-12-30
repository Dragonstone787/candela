// App messages (kit/banner.js, kit/status-chips.js) on the kit page in a
// browser: what screen readers hear, × and where the focus goes, the safety
// banner over everything (a modal dialog and a popover opened after it
// included), and the status chips in their order, sideways on a phone.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';

const skip = await skipReason();

/** The light pane of the kit page. */
const L = 'cd-section[data-theme="light"]';

describe('banners and status chips', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  /** @type {import('playwright-core').Page} */
  let page;
  /** @type {string[]} */
  let problems;
  before(async () => {
    h = await start();
    ({ page, problems } = await h.page({ width: 1600, height: 1000 }));
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${L} cd-status-chips .kit-chip`);
  });
  after(() => h?.close());

  /** The focused element's text or name. */
  const focused = () => page.evaluate(() => {
    const a = document.activeElement;
    return a?.getAttribute('aria-label') || a?.textContent?.trim() || a?.localName;
  });
  /** What is drawn at the middle of an element: whether it is that element or in it. @param {string} sel */
  const onTop = (sel) => page.evaluate((s) => {
    const el = document.querySelector(s);
    if (!el) return false;
    const r = el.getBoundingClientRect();
    return el.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
  }, sel);

  test('a banner is a status, or an alert when it is bad; each has its part name', async () => {
    const banners = await page.evaluate((l) => [...document.querySelectorAll(`${l} cd-banner`)]
      .map((b) => `${b.getAttribute('tone')} ${b.getAttribute('role')} ${b.getAttribute('data-part')} ${b.hasAttribute('popover') ? 'popover' : 'in the flow'}`), L);
    assert.deepEqual(banners, [
      'info status banner in the flow', 'ok status banner in the flow', 'warn status banner in the flow',
      'bad alert banner in the flow', 'safety alert safety in the flow',
    ]);
  });

  test('× hides a banner, tells its owner, and the focus goes on to what follows it', async () => {
    const update = `${L} cd-banner[heading="Update ready"]`;
    await page.evaluate((s) => {
      const w = /** @type {any} */ (window);
      w.bannerClosed = 0;
      document.querySelector(s)?.addEventListener('close', () => { w.bannerClosed += 1; });
    }, update);
    assert.equal(await page.getAttribute(`${update} .kit-banner-close`, 'aria-label'), 'Dismiss');
    await page.focus(`${update} .kit-banner-close`);
    await page.keyboard.press('Enter');
    assert.equal(await page.evaluate((s) => document.querySelector(s)?.hasAttribute('hidden'), update), true);
    assert.equal(await page.isVisible(update), false);
    assert.equal(await page.evaluate(() => /** @type {any} */ (window).bannerClosed), 1);
    assert.equal(await focused(), 'Try again', 'the next control after the banner');
  });

  test('the safety banner shows on top of everything: the page, and a dialog or a popover opened after it', async () => {
    await page.click(`${L} cd-button[label="Show the safety banner"] button`);
    const safety = 'body > cd-banner[tone="safety"]';
    await page.waitForSelector(`${safety}:popover-open`);
    const box = await page.evaluate((s) => {
      const el = /** @type {HTMLElement} */ (document.querySelector(s));
      const r = el.getBoundingClientRect();
      return { part: el.dataset.part, role: el.getAttribute('role'), top: r.top, left: r.left, width: r.width, position: getComputedStyle(el).position };
    }, safety);
    assert.deepEqual(box, { part: 'safety', role: 'alert', top: 0, left: 0, width: 1600, position: 'fixed' });
    assert.ok(await onTop(safety));

    // A modal dialog opened after it would cover it: the banner is shown again, so
    // it is the newest in the top layer. (The dialog makes it inert, so a click
    // can't find it there; a screenshot shows it on top.)
    await page.evaluate((s) => {
      const w = /** @type {any} */ (window);
      w.raised = 0;
      document.querySelector(s)?.addEventListener('toggle', (e) => { if (/** @type {ToggleEvent} */ (e).newState === 'open') w.raised += 1; });
      const d = document.createElement('dialog');
      d.id = 'cover';
      d.textContent = 'A dialog over the whole window';
      d.style.setProperty('inset', '0');
      d.style.setProperty('width', '100vw');
      d.style.setProperty('max-width', '100vw');
      d.style.setProperty('height', '100vh');
      d.style.setProperty('max-height', '100vh');
      document.body.append(d);
      d.showModal();
    }, safety);
    await until(page, () => /** @type {any} */ (window).raised === 1);
    assert.ok(await page.evaluate((s) => document.querySelector(s)?.matches(':popover-open'), safety));
    await page.evaluate(() => { const d = /** @type {HTMLDialogElement} */ (document.getElementById('cover')); d.close(); d.remove(); });

    // And so is it over a popover shown after it.
    await page.evaluate(() => {
      const p = document.createElement('div');
      p.id = 'cover';
      p.popover = 'manual';
      p.textContent = 'A popover over the whole window';
      p.style.setProperty('inset', '0');
      p.style.setProperty('width', '100vw');
      p.style.setProperty('height', '100vh');
      document.body.append(p);
      p.showPopover();
    });
    await until(page, (s) => {
      const el = document.querySelector(s);
      const r = el?.getBoundingClientRect();
      return !!el && !!r && el.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
    }, safety);
    await page.evaluate(() => document.getElementById('cover')?.remove());

    await page.click(`${safety} .kit-banner-close`);
    assert.equal(await page.$(safety), null, 'the sample goes with ×');
  });

  test('status chips: the alert first, then the warning, then the others in their order', async () => {
    const chips = `${L} cd-status-chips`;
    const row = await page.evaluate((s) => {
      const list = document.querySelector(`${s} ul`);
      return {
        role: list?.getAttribute('role'),
        name: list?.getAttribute('aria-label'),
        chips: [...(list?.querySelectorAll('li > .kit-chip') ?? [])].map((c) => `${c.localName} ${c.getAttribute('data-part')} ${c.textContent?.replace(/\s+/g, ' ').trim()}`),
      };
    }, chips);
    assert.deepEqual(row, {
      role: 'list',
      name: 'Status',
      chips: [
        'a status-chip Alert: Coolant 41 °C', 'a status-chip Warning: Pump 2 400 rpm', 'a status-chip CPU 54 °C', 'a status-chip GPU 61 °C',
        'a status-chip Cooling Balanced', 'button status-chip Lighting Aurora', 'span status-chip Playing game.exe',
      ],
    });
    // A chip out of sight scrolls into it when it gets the focus.
    await page.focus(`${chips} button.kit-chip`);
    assert.ok(await page.evaluate((s) => /** @type {HTMLElement} */ (document.querySelector(`${s} ul`)).scrollLeft > 0, chips), 'the row scrolled');
    await page.keyboard.press('Enter');
    await page.waitForSelector('cd-toast:has-text("Lighting chip pressed"), .toast:has-text("Lighting chip pressed")');
  });

  test('a chip that changes keeps its place in the order: a new alert goes first', async () => {
    const chips = `${L} cd-status-chips`;
    await page.evaluate((s) => {
      const el = /** @type {any} */ (document.querySelector(s));
      el.chips = el.chips.map((/** @type {any} */ c) => (c.key === 'gpu' ? { ...c, tone: 'bad', value: '91 °C' } : c));
    }, chips);
    await until(page, (s) => document.querySelector(`${s} li:first-child .kit-chip`)?.textContent?.includes('GPU'), chips);
    const order = await page.evaluate((s) => [...document.querySelectorAll(`${s} .kit-chip-label`)].map((e) => e.textContent), chips);
    assert.deepEqual(order, ['GPU', 'Coolant', 'Pump', 'CPU', 'Cooling', 'Lighting', 'Playing'], 'two alerts: in their order, before the warning');
  });

  test('nothing went wrong on the way', () => {
    assert.deepEqual(problems, []);
  });
});

describe('status chips and banners on a phone', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  test('the chips scroll sideways, never wrap, and are 44 px targets; × on a banner too', async () => {
    const { page, problems, context } = await h.page({ width: 390, height: 844, touch: true });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${L} cd-status-chips .kit-chip`);
    const row = await page.evaluate((l) => {
      const list = /** @type {HTMLElement} */ (document.querySelector(`${l} cd-status-chips ul`));
      const chips = [...list.querySelectorAll('.kit-chip')].map((c) => c.getBoundingClientRect());
      const close = [...document.querySelectorAll(`${l} .kit-banner-close`)].map((c) => c.getBoundingClientRect());
      return {
        scrolls: list.scrollWidth > list.clientWidth,
        oneLine: new Set(chips.map((r) => Math.round(r.top))).size === 1,
        lowest: Math.min(...chips.map((r) => r.height)),
        close: close.map((r) => `${Math.round(r.width)}×${Math.round(r.height)}`),
        wider: document.documentElement.scrollWidth > window.innerWidth,
      };
    }, L);
    assert.deepEqual(row, { scrolls: true, oneLine: true, lowest: 44, close: ['44×44', '44×44'], wider: false });
    assert.deepEqual(problems, []);
    await context.close();
  });
});
