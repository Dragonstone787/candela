// Settings → Appearance's By time colour scheme in a browser, with the browser's
// clock faked: light from one time of day until another, dark the rest. The page
// switches exactly when the clock passes a time (one timer to the next change,
// no polling), and checks again when it comes back from sleep (the window shown
// or focused again, when a timer may not have run); the two times are saved and
// can be undone; the next start paints by the clock before the service answers.
// Every console error, uncaught error, policy violation or request the pretend
// service doesn't answer fails a test.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';
import { allDrawn, canvasOf, changes, PAGE, READY, schemeOf, service } from './appearance-service.js';

const skip = await skipReason();

/** A time on the day of the tests, in the browser's (and this computer's) time zone. @param {string} hhmm @param {number} [day] */
const at = (hhmm, day = 12) => new Date(`2026-12-${String(day).padStart(2, '0')}T${hhmm}:00`);
/** Waits until the page shows a theme. @param {import('playwright-core').Page} page @param {string} id */
const shows = (page, id) => until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, canvasOf(id));
/** The light or dark the page shows. @param {import('playwright-core').Page} page */
const kind = (page) => page.evaluate(() => document.documentElement.dataset.theme);

/** What the "?" of the two times says of now. @param {import('playwright-core').Page} page */
const timesNow = (page) => page.evaluate(() => /** @type {any} */ (document.querySelector('#setting-scheme-times cd-help'))?.text ?? '');

describe('Settings → Appearance: By time', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/test/browser/appearance-boot.js' }); });
  after(() => h?.close());

  test('the page turns dark when the clock passes the dark time and light at the light time, with one timer and no polling', async () => {
    const { api } = service({ appearance: { mode: 'time', light: 'github-light', dark: 'dracula' } });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    // Paused at 18:59 sharp: an installed clock that isn't paused keeps running
    // until the page first reads it, so a page that took over a second to load
    // would start after 18:59:00 and pass 19:00 during the 59 s below.
    await page.clock.install({ time: at('18:58') });
    await page.clock.pauseAt(at('18:59'));
    await page.goto(`${h.url}/${PAGE}`);
    await shows(page, 'github-light');
    assert.equal(await kind(page), 'light');
    await page.waitForSelector(READY);
    assert.equal(await schemeOf(page), 'time');
    assert.equal(await timesNow(page), 'Light now, dark from 19:00.');
    // A second before: still light.
    await page.clock.runFor(59_000);
    assert.equal(await kind(page), 'light');
    // The minute passes 19:00: dark at once.
    await page.clock.runFor(1_000);
    await shows(page, 'dracula');
    assert.equal(await kind(page), 'dark');
    assert.equal(await timesNow(page), 'Dark now, light from 07:00.');
    // The next morning at 07:00, through midnight: light again.
    await page.clock.runFor('11:59:59');
    assert.equal(await kind(page), 'dark');
    await page.clock.runFor(1_000);
    await shows(page, 'github-light');
    // The look this browser remembers knows the times, for the next start.
    const look = await page.evaluate(() => JSON.parse(localStorage.getItem('candela.look') || 'null'));
    assert.deepEqual([look.mode, look.times], ['time', [7 * 60, 19 * 60]]);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('after sleep, when no timer ran: the page checks the clock as soon as it is shown or focused again', async () => {
    const { api } = service({ appearance: { mode: 'time', light: 'github-light', dark: 'dracula', light_from: '06:30', dark_from: '20:15' } });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await page.clock.install({ time: at('12:00') });
    await page.goto(`${h.url}/${PAGE}`);
    await shows(page, 'github-light');
    // The computer sleeps through the evening: the clock jumps, no timer fires.
    await page.clock.setSystemTime(at('23:00'));
    assert.equal(await kind(page), 'light');
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await shows(page, 'dracula');
    // Asleep through the night, waking when the tab is shown again (the live
    // connection reconnects then too). The timers' own switching is the test above:
    // the fake clock's timers don't run right after a jump like this.
    await page.clock.setSystemTime(at('08:00', 13));
    assert.equal(await kind(page), 'dark');
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await shows(page, 'github-light');
    // The live connection, which the pretend service doesn't answer, is the only thing that may complain.
    assert.deepEqual(problems.filter((p) => !/WebSocket connection to .*\/api\/live/.test(p)), []);
    await context.close();
  });

  test('By time picked: its two times show, a time typed is saved once and can be undone, two equal times are refused', async () => {
    const { api, state } = service({ appearance: { light: 'github-light', dark: 'dracula' } });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await page.clock.install({ time: at('20:00') });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    await shows(page, 'github-light');
    const times = page.locator('#setting-scheme-times input');
    assert.deepEqual([await times.first().isDisabled(), await times.last().isDisabled()], [true, true], 'the times are off until By time is picked');
    await page.locator('#setting-scheme label', { hasText: 'By time' }).click();
    // 20:00 is after 19:00: dark.
    await shows(page, 'dracula');
    assert.deepEqual(changes(calls), ['PUT /api/appearance {"mode":"time"}']);
    assert.equal(state.appearance.mode, 'time');
    await page.waitForSelector('cd-toast[data-action]');
    assert.equal(await page.locator('cd-toast[data-action] .toast-msg').last().innerText(), 'By time: light from 07:00 until 19:00, dark the rest of the day.');
    const lightFrom = page.getByLabel('Light from', { exact: true });
    const darkFrom = page.getByLabel('Dark from', { exact: true });
    assert.deepEqual([await lightFrom.inputValue(), await darkFrom.inputValue()], ['07:00', '19:00']);
    assert.equal(await lightFrom.getAttribute('type'), 'time');
    // Dark from 21:30: saved once the field rests, and it's light again until then.
    await darkFrom.fill('21:30');
    await page.clock.runFor(700);
    await shows(page, 'github-light');
    assert.equal(changes(calls).at(-1), 'PUT /api/appearance {"dark_from":"21:30"}');
    assert.equal(state.appearance.dark_from, '21:30');
    assert.equal(await timesNow(page), 'Light now, dark from 21:30.');
    await until(page, () => document.querySelectorAll('cd-toast[data-action]').length >= 2);
    assert.equal(await page.locator('cd-toast[data-action] .toast-msg').last().innerText(), 'Light from 07:00 until 21:30, dark the rest of the day.');
    // Undo: 19:00 again, so dark.
    await page.locator('cd-toast[data-action]').last().getByRole('button', { name: 'Undo' }).click();
    await shows(page, 'dracula');
    assert.equal(changes(calls).at(-1), 'PUT /api/appearance {"dark_from":"19:00"}');
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('#setting-scheme-times cd-input:last-of-type input'))?.value === '19:00');
    // Light and dark can't start at the same time: nothing is sent.
    const sent = changes(calls).length;
    await lightFrom.fill('19:00');
    await page.clock.runFor(700);
    await until(page, () => [...document.querySelectorAll('cd-toast')].some((t) => /can’t start at the same time/.test(t.textContent || '')));
    assert.equal(changes(calls).length, sent);
    assert.equal(state.appearance.light_from, '07:00');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the next start paints by the clock before the service answers', async () => {
    let answer = () => {};
    /** @type {Promise<unknown>} */
    let gate = Promise.resolve();
    const { api } = service({ appearance: { mode: 'time', light: 'github-light', dark: 'dracula' } });
    const get = /** @type {(r: unknown) => unknown} */ (api['GET /api/appearance']);
    api['GET /api/appearance'] = async (/** @type {unknown} */ r) => { await gate; return get(r); };
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'light', api });
    await page.clock.install({ time: at('10:00') });
    await page.goto(`${h.url}/#/kit`);
    await shows(page, 'github-light');
    // The theme for the other half of the day is worked out and remembered in the background.
    await until(page, () => !!JSON.parse(localStorage.getItem('candela.look') || '{}').dark?.roles);
    // The evening: the service is slow, and the remembered look paints the dark theme first.
    gate = new Promise((ok) => { answer = () => ok(undefined); });
    await page.clock.setSystemTime(at('22:00'));
    await page.reload({ waitUntil: 'domcontentloaded' });
    const first = await page.evaluate(() => ({ theme: document.documentElement.dataset.theme, canvas: document.documentElement.style.getPropertyValue('--canvas') }));
    assert.deepEqual(first, { theme: 'dark', canvas: canvasOf('dracula') });
    answer();
    await page.waitForSelector('cd-graph .kit-graph-plot');
    await shows(page, 'dracula');
    assert.deepEqual(problems, []);
    await context.close();
  });
});
