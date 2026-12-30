// Pages that load the first time they open (core.js, registerPage), with the
// shell's address handling (shell.js, followAddress and preloadOnIntent): the
// view on show stays while a page loads, a page that loads late never replaces a
// later one, a page that can't load says so, unsaved work is asked about once
// the page has loaded, and a link the pointer or the focus rests on loads its
// page ahead.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';

const skip = await skipReason();

describe('pages that load when they open', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/test/browser/pages-load-boot.js' }); });
  after(async () => { await h?.close(); });

  /** A new page on the home page. */
  async function home() {
    const p = await h.page();
    await p.page.goto(`${h.url}/#/home`);
    await until(p.page, () => document.documentElement.dataset.booted === 'true' && !!document.querySelector('#main > .page-home'));
    return p;
  }

  /** @param {import('playwright-core').Page} page */
  const view = (page) => page.evaluate(() => ({
    page: document.querySelector('#main > .page')?.className ?? null,
    hash: location.hash,
    title: document.title,
    asked: /** @type {any} */ (window).t.asked.join(' '),
  }));
  /** @param {import('playwright-core').Page} page @param {string} hash */
  const go = (page, hash) => page.evaluate((x) => { location.hash = x; }, hash);
  /** @param {import('playwright-core').Page} page @param {string} name */
  const asked = (page, name) => until(page, (n) => /** @type {any} */ (window).t.asked.includes(n), name);
  /** @param {import('playwright-core').Page} page @param {string} name */
  const release = (page, name) => page.evaluate((n) => /** @type {any} */ (window).t.open[n](), name);
  /** Two frames, for whatever was queued. @param {import('playwright-core').Page} page */
  const frames = (page) => page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));

  test('a page loads the first time it opens, and the view on show stays meanwhile', async () => {
    const { page, context, problems } = await home();
    await go(page, '#/slow');
    await asked(page, 'slow');
    await frames(page);
    assert.deepEqual(await view(page), { page: 'page page-home', hash: '#/slow', title: 'Home – Candela', asked: 'slow' });
    await release(page, 'slow');
    await until(page, () => !!document.querySelector('#main > .page-slow'));
    assert.equal(await page.title(), 'Page slow – Candela');
    // Loaded once: it opens again at once.
    await go(page, '#/home');
    await until(page, () => !!document.querySelector('#main > .page-home'));
    await go(page, '#/slow');
    await until(page, () => !!document.querySelector('#main > .page-slow'));
    assert.equal((await view(page)).asked, 'slow');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a page that loads late never replaces the view asked for after it', async () => {
    const { page, context, problems } = await home();
    await go(page, '#/slow');
    await asked(page, 'slow');
    await go(page, '#/editor');
    await until(page, () => !!document.querySelector('#main > .page-editor'));
    await release(page, 'slow');
    await frames(page);
    assert.deepEqual(await view(page), { page: 'page page-editor', hash: '#/editor', title: 'Editor – Candela', asked: 'slow' });
    // Back to the address that was loading: the view on show stays (nothing to load).
    await go(page, '#/later');
    await asked(page, 'later');
    await go(page, '#/editor');
    await release(page, 'later');
    await frames(page);
    assert.deepEqual(await view(page), { page: 'page page-editor', hash: '#/editor', title: 'Editor – Candela', asked: 'slow later' });
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a page that can’t be loaded says so, under its own address; one whose file didn’t come loads the website again first, once', async () => {
    const { page, context, problems } = await home();
    /** The times the website was loaded again. @type {string[]} */
    const loads = [];
    page.on('request', (r) => { if (r.isNavigationRequest() && r.frame() === page.mainFrame()) loads.push(r.url()); });
    for (const name of ['empty', 'broken']) {
      await go(page, `#/${name}`);
      await until(page, () => !!document.querySelector('#main > .page-unloaded'));
      const shown = await page.evaluate(() => ({
        text: /** @type {HTMLElement} */ (document.querySelector('#main > .page-unloaded')).innerText,
        button: document.querySelector('#main > .page-unloaded button')?.textContent?.trim(),
      }));
      assert.match(shown.text, /This page couldn’t be loaded/);
      assert.equal(shown.button, 'Load again');
      assert.equal(await page.title(), 'Not loaded – Candela');
      assert.equal(await page.evaluate(() => location.hash), `#/${name}`);
      await go(page, '#/home');
      await until(page, () => !!document.querySelector('#main > .page-home'));
    }
    // The empty page's module came (it sets nothing): no load again. The broken page's file
    // is missing: the website loaded again once (still at its address, above), then the page said so.
    assert.deepEqual(loads, [`${h.url}/`]);
    // Said in the console, as the failed file itself is.
    assert.equal(problems.filter((p) => /^console warning: Candela: the broken page couldn't be loaded; loading the website again\. TypeError/.test(p)).length, 1, problems.join('\n'));
    assert.equal(problems.filter((p) => /^console error: Candela: the broken page couldn't be loaded\. TypeError/.test(p)).length, 1, problems.join('\n'));
    assert.equal(problems.filter((p) => /the broken page couldn't be loaded/.test(p)).length, 2, problems.join('\n'));
    assert.equal(problems.filter((p) => /the empty page couldn't be loaded/.test(p)).length, 1, problems.join('\n'));
    assert.equal(problems.filter((p) => /status of 404/.test(p)).length, 2, problems.join('\n'));
    assert.deepEqual(problems.filter((p) => !/couldn't be loaded|status of 404/.test(p)), []);
    await context.close();
  });

  test('a page that throws while it is built says so, and the log is told without what was typed', async () => {
    const p = await h.page({ api: { 'POST /api/log/page-error': {} } });
    const { page, context, problems, calls } = p;
    await page.goto(`${h.url}/#/throws`);
    await until(page, () => !!document.querySelector('#main > .page-throws .empty-title'));
    const shown = await page.locator('#main > .page-throws').innerText();
    assert.match(shown, /This page ran into an error/);
    assert.match(shown, /Error: the reading is … here/);
    assert.doesNotMatch(shown, /my own text|at mount/);
    assert.equal(await page.locator('#main > .page-throws a[href="#/settings/expert/problem-report"]').count(), 1);
    // An error nothing caught is told too; the browser's own notes aren't.
    await page.evaluate(() => { window.dispatchEvent(new ErrorEvent('error', { message: 'ResizeObserver loop completed with undelivered notifications.' })); });
    await page.evaluate(() => { setTimeout(() => { throw new Error('later'); }); });
    const told = async () => calls.filter((c) => c.path === '/api/log/page-error').map((c) => /** @type {any} */ (c.body));
    for (let i = 0; i < 50 && (await told()).length < 2; i++) await page.waitForTimeout(20);
    const [first, second] = await told();
    assert.equal(first.message, 'Error: the reading is … here');
    assert.match(first.file, /^\/test\/browser\/pages-load-boot\.js$/);
    assert.ok(first.line > 0);
    assert.equal(second.message, 'Error: later');
    assert.deepEqual(problems.filter((p) => !/ran into an error|uncaught: later/.test(p)), []);
    await context.close();
  });

  test('unsaved work is asked about once the page has loaded, and staying keeps the address', async () => {
    const { page, context, problems } = await home();
    await go(page, '#/editor');
    await until(page, () => !!document.querySelector('#main > .page-editor'));
    await page.evaluate(() => { /** @type {any} */ (window).t.dirty = true; });
    await go(page, '#/slow');
    await asked(page, 'slow');
    await frames(page);
    assert.equal(await page.evaluate(() => document.querySelector('dialog[open]')), null, 'not asked before the page loaded');
    await release(page, 'slow');
    await page.waitForSelector('dialog[open]');
    assert.match(await page.locator('dialog[open]').innerText(), /Not saved yet: the test draft/);
    assert.equal(await page.evaluate(() => location.hash), '#/editor', 'the address goes back while asking');
    await page.locator('dialog[open] button', { hasText: 'Stay' }).click();
    await frames(page);
    assert.deepEqual(await view(page), { page: 'page page-editor', hash: '#/editor', title: 'Editor – Candela', asked: 'slow' });
    // Leaving: the page is loaded now, so it is asked at once.
    await go(page, '#/slow');
    await page.waitForSelector('dialog[open]');
    await page.locator('dialog[open] button', { hasText: 'Leave' }).click();
    await until(page, () => !!document.querySelector('#main > .page-slow'));
    assert.equal(await page.evaluate(() => location.hash), '#/slow');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a link the pointer or the keyboard rests on loads its page ahead', async () => {
    const { page, context, problems } = await home();
    await page.evaluate(() => {
      for (const [i, name] of ['slow', 'later'].entries()) {
        const a = document.createElement('a');
        a.href = `#/${name}`;
        a.id = `to-${name}`;
        a.textContent = `To ${name}`;
        // Above the app, through the CSSOM (the policy refuses style attributes).
        Object.assign(a.style, { position: 'fixed', zIndex: '9999', left: '400px', top: `${200 + i * 40}px`, padding: '8px', background: 'white' });
        document.body.append(a);
      }
    });
    await page.hover('#to-slow');
    await asked(page, 'slow');
    await page.focus('#to-later');
    await asked(page, 'later');
    // Ahead only: the view on show stays.
    assert.deepEqual(await view(page), { page: 'page page-home', hash: '#/home', title: 'Home – Candela', asked: 'slow later' });
    await release(page, 'slow');
    await page.click('#to-slow');
    await until(page, () => !!document.querySelector('#main > .page-slow'));
    assert.equal((await view(page)).asked, 'slow later', 'nothing loaded twice');
    assert.deepEqual(problems, []);
    await context.close();
  });
});
