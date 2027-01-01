// The demo as it is published (web/demo/, built and served from a subfolder by
// demo-site.js): every page of the website opens in it without an error, a failed
// request, a request to anywhere else or a cookie; it moves; what a visitor changes
// works, is still there the next time and goes with "Start over"; the rest says it isn't
// in the demo; and the bar covers nothing on a phone, in every language.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { PAGES } from './demo-pages.js';
import { startDemo } from './demo-site.js';
import { firstWait, sameNamedButtons, skipReason, until } from './harness.js';

const skip = await skipReason();

/**
 * Buttons that may share a name: − and + beside a number field (out of the Tab
 * order: the field steps with the arrow keys), the keys of a keyboard's picture
 * that are there twice (left and right, the number pad's Enter), and one action
 * offered twice (a profile's Run in the list and in its head; New in a card's head
 * and in its empty state).
 */
const SAME_NAME_OK = /^(?:Less|More|Alt|Ctrl|Enter|Shift|Win|Run .+|New calculated sensor)$/;

describe('the demo', { skip, concurrency: 4 }, () => {
  /** @type {Awaited<ReturnType<typeof startDemo>>} */
  let h;
  before(async () => { h = await startDemo(); });
  after(async () => { await h?.close(); });

  /** Opens an address of the demo and waits until its page shows. @param {import('playwright-core').Page} page @param {string} hash */
  async function open(page, hash) {
    await page.goto('about:blank');
    await firstWait(page, async () => {
      await page.goto(`${h.url}#/${hash}`);
      await until(page, () => document.querySelector('.page:not([hidden]) h1, cd-page-header h1, .shell-title-text')?.textContent?.trim(), undefined, 15000);
    });
  }
  /** @param {import('playwright-core').Page} page */
  const unknown = (page) => page.evaluate(async () => (await /** @type {any} */ (window).candelaDemo).unknown);
  /** What the demo's service answers. @param {import('playwright-core').Page} page @param {string} path */
  const get = (page, path) => page.evaluate((p) => fetch(p).then((r) => r.json()), path);
  /** Waits until the service's answer is as `right` wants it. @param {import('playwright-core').Page} page @param {string} path @param {(answer: any) => unknown} right */
  async function answers(page, path, right) {
    let a;
    for (let i = 0; i < 80; i++) {
      a = await get(page, path);
      if (right(a)) return a;
      await page.waitForTimeout(50);
    }
    return assert.fail(`${path} is still ${JSON.stringify(a).slice(0, 400)}`);
  }
  const startOverButton = (/** @type {import('playwright-core').Page} */ page) => page.locator('.demo-bar-reset');

  test('every page opens, with an answer for all it asks', async () => {
    const left = [...PAGES];
    assert.ok(left.length > 50, `${left.length} pages`);
    /** @type {string[]} */
    const wrong = [];
    const visitor = async () => {
      const { page, context, problems } = await h.page();
      for (let hash; (hash = left.shift()) !== undefined;) {
        await open(page, hash);
        await page.waitForTimeout(700);
        // The kit's page shows its own.
        const asked = await unknown(page), toasts = hash === 'kit' ? [] : await page.locator('cd-toast').allInnerTexts();
        wrong.push(...[...problems.splice(0), ...asked.map((/** @type {string} */ a) => `not answered: ${a}`), ...toasts.map((t) => `toast: ${t}`)].map((w) => `#/${hash}: ${w}`));
        // Two buttons with one name: a screen reader can't tell which is which (the kit's page shows each part many times).
        if (hash !== 'kit') wrong.push(...Object.entries(await sameNamedButtons(page)).filter(([name]) => !SAME_NAME_OK.test(name)).map(([name, n]) => `#/${hash}: ${n} buttons named “${name}”`));
      }
      assert.deepEqual(await context.cookies(), []);
      await context.close();
    };
    await Promise.all([1, 2, 3, 4, 5, 6].map(visitor));
    // Pictures the made-up PC hasn't and the manufacturers' packages, which the pages do without (tools/plan.js, `none`).
    const without = /not answered: \/api\/(?:audio\/apps\/[^/]+\/icon|games\/(?:art|icons)\/|media\/art|makers$)/;
    assert.deepEqual(wrong.filter((w) => !without.test(w)), []);
  });

  test('the first opening is small', async () => {
    const { page, context, sent } = await h.page();
    await open(page, '');
    await page.waitForTimeout(1500);
    assert.ok(sent() > 100_000 && sent() < 1_500_000, `${Math.round(sent() / 1000)} kB sent, compressed`);
    await context.close();
  });

  test('a module of its start that fails once: it loads again by itself, as the website does', async () => {
    const { page, context, problems } = await h.page();
    /** @type {string[]} */
    const loads = [];
    page.on('request', (r) => { if (r.isNavigationRequest() && r.frame() === page.mainFrame()) loads.push(r.url()); });
    let failing = 1;
    await page.route('**/js/kit/toast.js', async (route) => {
      if (failing-- > 0) await route.abort('failed');
      else await route.fallback();
    });
    await firstWait(page, async () => {
      await page.goto(`${h.url}#/home`);
      await until(page, () => document.querySelector('.page:not([hidden]) h1, cd-page-header h1, .shell-title-text')?.textContent?.trim(), undefined, 15000);
    });
    assert.equal(loads.length, 2);
    await until(page, () => document.readyState === 'complete');
    assert.deepEqual(await page.evaluate(() => Object.keys(sessionStorage)), []);
    assert.deepEqual(problems, [`failed: ${h.url}js/kit/toast.js net::ERR_FAILED`, 'console error: Failed to load resource: net::ERR_FAILED']);
    await context.close();
  });

  test('it moves: the lights, the readings and their graphs', async () => {
    const { page, context } = await h.page();
    await open(page, 'home');
    const picture = () => page.locator('cd-home-device .home-art').first().screenshot().then((b) => b.toString('base64'));
    await page.locator('cd-home-device .home-art canvas').first().waitFor();
    const before = await picture(), readings = await get(page, '/api/signals');
    await page.waitForTimeout(1500);
    assert.notEqual(await picture(), before);
    const now = await get(page, '/api/signals');
    assert.ok(Object.keys(now.signals).filter((k) => now.signals[k] !== readings.signals[k]).length > 20);
    await context.close();
  });

  test('a layer, the brightness and quick lighting', async () => {
    const { page, context, problems } = await h.page();
    await open(page, 'lighting');
    const layers = page.locator('[data-part="layers"] .item');
    await layers.first().waitFor();
    assert.equal(await startOverButton(page).isVisible(), false, 'nothing was changed yet');
    // The list has the top layer first.
    await layers.last().getByRole('switch').click();
    await answers(page, '/api/scene', (s) => s.layers[0].enabled === false);
    assert.ok(await startOverButton(page).isVisible());

    await page.locator('cd-nav .shell-now-sum').click();
    const now = page.locator('#shell-now cd-now');
    await now.locator('input[type="range"]').first().focus();
    for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowLeft');
    await answers(page, '/api/status', (s) => s.brightness < 1);
    await now.getByRole('button', { name: 'Red' }).click();
    await answers(page, '/api/lighting/quick', (s) => s.quick);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the on-screen display: its picture, a layer more, over the page; a hotkey says what it did', async () => {
    const { page, context, problems } = await h.page();
    await open(page, 'osd');
    await until(page, () => {
      const c = /** @type {HTMLCanvasElement | null} */ (document.querySelector('.osdp-layer canvas:not([hidden])'));
      if (!c?.width) return false;
      const g = /** @type {CanvasRenderingContext2D} */ (Object.assign(document.createElement('canvas'), { width: c.width, height: c.height }).getContext('2d'));
      g.drawImage(c, 0, 0);
      return g.getImageData(0, 0, c.width, c.height).data.some((v, i) => i % 4 === 0 && v > 200);
    });
    await page.locator('.osds-row').nth(1).getByRole('switch').click();
    await answers(page, '/api/osd', (d) => d.settings.layers[1].enabled);
    await page.evaluate(() => fetch('/api/osd/preview', { method: 'POST', body: '{"seconds":3}' }));
    await until(page, () => document.querySelectorAll('.demo-osd > *').length >= 3);
    await until(page, () => !document.querySelector('.demo-osd > *'));
    await page.keyboard.press('Control+Alt+l');
    await until(page, () => document.querySelector('.demo-osd > *'));
    await answers(page, '/api/quick', (q) => q.lighting === false);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a profile: run, still running the next time, forgotten with Start over', async () => {
    const { page, context, problems } = await h.page();
    const running = () => page.locator('.pf-running').evaluateAll((l) => l.map((e) => /** @type {HTMLElement} */ (e.closest('.pf-tile')).dataset.profile));
    await open(page, 'profiles');
    await page.getByRole('button', { name: 'Run Night' }).click();
    await until(page, () => document.querySelector('.pf-tile[data-profile="Night"] .pf-running'));
    await open(page, 'profiles');
    await page.locator('.pf-running').waitFor();
    assert.deepEqual(await running(), ['Night']);
    await Promise.all([page.waitForEvent('load'), startOverButton(page).click()]);
    await until(page, () => document.querySelector('.shell-title-text')?.textContent?.trim() === 'Home');
    assert.equal((await get(page, '/api/status')).active_profile, 'Default');
    assert.equal(await startOverButton(page).isVisible(), false);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a fan’s mode, and a curve by the keyboard', async () => {
    const { page, context, problems } = await h.page();
    await open(page, 'cooling');
    await page.locator('cd-channel-row cd-select[data-role="mode"] select').first().selectOption('fixed');
    await answers(page, '/api/fans', (f) => f.channels[0].config.mode === 'fixed');
    await open(page, 'cooling/curves');
    const dot = page.locator('svg.curve-svg [tabindex="0"]').first();
    await dot.waitFor();
    const [[, was]] = (await get(page, '/api/fans')).curves[0].points;
    await dot.focus();
    for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowUp');
    await page.getByRole('button', { name: 'Apply', exact: true }).click();
    await answers(page, '/api/fans', (f) => f.curves[0].points[0][1] > was);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Home’s cards, a theme and the language', async () => {
    const { page, context, problems } = await h.page();
    await open(page, 'home');
    await page.locator('cd-button[icon="edit"] button').first().click();
    const edit = page.locator('.home-editbar');
    await page.locator('cd-home-page .home-card [data-act="remove"] button').first().click();
    await edit.locator('cd-button[primary] button').click();
    await answers(page, '/api/dashboards', (d) => !d.dashboards[0].auto && d.dashboards[0].sections.length > 0);
    await open(page, 'settings/appearance');
    await page.locator('#setting-scheme input[value="dark"]').check({ force: true });
    await until(page, () => document.documentElement.dataset.theme === 'dark');
    await open(page, 'settings/general');
    await page.locator('#setting-language select').press('Shift'); // selectOption() is a script's doing, which keeps nothing (hold.js)
    await Promise.all([page.waitForEvent('load'), page.locator('#setting-language select').selectOption('de')]);
    await until(page, () => document.querySelector('.shell-title-text')?.textContent?.trim() === 'Einstellungen');
    assert.match(await page.locator('.demo-bar').innerText(), /nichts ist angeschlossen/);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a link to it says its language: until something is kept, and nonsense is left out', async () => {
    const { page, context, problems } = await h.page({ language: 'en-GB' });
    const title = (/** @type {string} */ is) => until(page, (t) => document.querySelector('.shell-title-text')?.textContent?.trim() === t, is);
    const search = () => new URL(page.url()).search, kept = () => page.evaluate(() => Object.keys(localStorage));
    await page.goto(`${h.url}?lang=xx#/settings/general`);
    await title('Settings');
    assert.equal(search(), '');
    await page.goto('about:blank');
    await page.goto(`${h.url}?lang=es#/settings/general`);
    await title('Configuración');
    await page.reload();
    await title('Configuración');
    assert.deepEqual([search(), await kept()], ['?lang=es', []], 'the address still says it, the browser keeps nothing');
    // Chosen by keys, as a person does: a change after them is kept, and the address has nothing left to say.
    await page.locator('#setting-language select').press('Shift');
    await Promise.all([page.waitForEvent('load'), page.locator('#setting-language select').selectOption('de')]);
    await title('Einstellungen');
    assert.deepEqual([search(), (await kept()).includes('candela.language')], ['', true]);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('recording a device: the guide leads through it, up to a pretend issue', async () => {
    const { page, context, problems } = await h.page();
    await open(page, 'capture');
    const step = (/** @type {number | null} */ n) => until(page, (want) => (document.querySelector('.demo-guide-n')?.textContent ?? '').includes(want) && !document.querySelector('.busy'), n ? `Step ${n} of 10` : '');
    const target = () => page.locator('.demo-here');
    await step(1);
    await page.locator('.cap-dev input').check();
    await page.locator('.btn.primary.demo-here').click();
    await step(2);
    await target().click(); // the maker's app
    await step(3);
    await page.locator('.demo-guide-do').click();
    await target().click();
    await step(4);
    await target().click(); // red
    await step(5);
    await page.locator('.cap-step-input').fill('fan 1 to 50 %');
    await page.keyboard.press('Enter');
    await step(6);
    await page.locator('.demo-app input[type=range]').fill('50');
    await step(7);
    await target().click();
    await step(8);
    assert.match(await page.locator('.cap-changes').allInnerTexts().then((t) => t.join(' ')), /30 → 50, as in the label/);
    await target().click();
    await step(9);
    assert.match(await page.locator('.demo-issue textarea').inputValue(), /1\. all lights red[^]*2\. fan 1 to 50 %/);
    assert.equal(context.pages().length, 1, 'GitHub isn’t opened');
    await target().click();
    await step(10);
    await target().click();
    await page.locator('.demo-issue').waitFor({ state: 'detached' });
    await page.locator('.demo-guide-do').click();
    await step(1);
    // Hidden, the page has its whole width again.
    await page.locator('.demo-guide-x').click();
    await page.locator('.demo-maker').waitFor({ state: 'hidden' });
    assert.equal(await page.evaluate(() => document.documentElement.classList.contains('demo-guided')), false);
    assert.deepEqual([...problems, ...await unknown(page)], []);
    await context.close();
  });

  test('what isn’t in it says so, once', async () => {
    const { page, context, problems } = await h.page();
    await open(page, 'settings/updates');
    await page.getByRole('button', { name: 'Check now' }).click();
    const said = 'Not in the demo: nothing is connected here.';
    await until(page, (s) => document.body.innerText.includes(s), said);
    await page.waitForTimeout(600);
    assert.equal(await page.evaluate((s) => document.body.innerText.split(s).length - 1, said), 1);
    // A file to save is a link to the service, not a request.
    await page.reload();
    await page.waitForTimeout(500);
    await page.evaluate(() => { const a = document.createElement('a'); a.href = '/api/setup/export'; a.download = ''; a.click(); });
    await page.locator('cd-toast').getByText(said).waitFor();
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the bar at 390 px, in every language: whole, over nothing', async () => {
    await Promise.all(['en-GB', 'de-DE', 'es-ES', 'fr-FR', 'pt-BR'].map(async (language) => {
      const { page, context, problems } = await h.page({ width: 390, height: 844, touch: true, language });
      await open(page, 'home');
      await page.evaluate(() => { /** @type {HTMLElement} */ (document.querySelector('.demo-bar-reset')).hidden = false; });
      const bar = await page.evaluate(() => {
        const b = /** @type {HTMLElement} */ (document.querySelector('.demo-bar')), r = b.getBoundingClientRect();
        const inside = [...b.children].map((c) => c.getBoundingClientRect());
        const under = [...document.querySelectorAll('button, a, input, select')].filter((e) => {
          if (b.contains(e)) return false;
          const q = e.getBoundingClientRect();
          return q.width > 0 && q.height > 0 && q.top < r.bottom - 0.5 && q.bottom > r.top && getComputedStyle(e).visibility !== 'hidden' && !!e.checkVisibility?.({ opacityProperty: true });
        }).map((e) => e.outerHTML.slice(0, 120));
        const say = /** @type {HTMLElement} */ (b.querySelector('.demo-bar-text'));
        return { height: r.height, wide: document.documentElement.scrollWidth - innerWidth, out: inside.filter((c) => c.left < 0 || c.right > innerWidth || c.height > r.height).length, cut: say.scrollWidth > say.clientWidth + 1 || say.scrollHeight > r.height - 4, touch: inside.slice(1).every((c) => c.height >= 40 && c.width >= 40), under };
      });
      assert.deepEqual(bar, { height: 44, wide: 0, out: 0, cut: false, touch: true, under: [] }, language);
      assert.deepEqual(problems, [], language);
      await context.close();
    }));
  });
});
