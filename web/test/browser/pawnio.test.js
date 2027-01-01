// The PawnIO notice of Devices and Fan control (js/pawnio.js) in a browser: while
// PawnIO isn't needed it stays hidden and loads nothing more; when it is, it says
// why for its kind of hardware, installs after the dialog, shows the install's
// steps and says when PawnIO is installed.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, start, until } from './harness.js';

const skip = await skipReason();

/** In place of js/main.js: a notice for every kind of hardware (Devices') and one for coolers (Fan control's). */
const BOOT = '/test/browser/pawnio-boot.js';
const FILES = {
  [BOOT]: `import { pawnioNotice } from '../../js/pawnio.js';
const life = new AbortController();
const all = pawnioNotice(life.signal);
all.id = 'all';
const aio = pawnioNotice(life.signal, { only: 'aio' });
aio.id = 'aio';
document.body.append(all, aio);
document.documentElement.dataset.booted = 'true';
`,
};

/** GET /api/system/pawnio's `dependency`, as docs/develop/api/system.md shows it. */
const DEP = {
  id: 'pawnio', name: 'PawnIO', kind: 'Driver', state: 'missing', optional: false,
  install: { method: 'direct', methods: ['direct', 'winget'], version: '2.0.0', source: 'pawnio.eu', prompt: true },
  links: [{ label: 'pawnio.eu', url: 'https://pawnio.eu/' }],
  job: null,
};
const REASONS = [
  { what: 'aio', names: ['Galahad II LCD'], text: 'The pump of your Galahad II LCD follows the CPU temperature, which PawnIO reads.' },
  { what: 'ram', names: ['CMH32GX5M2B6000C30'], text: 'Your Corsair memory’s lighting goes over the SMBus, which PawnIO opens.' },
];
/** What the website asks for once PawnIO is installed: the status (and with it the updater's), the devices. */
const AFTER = { '/api/status': { this_pc: true, version: '0.1.19', platform: 'windows' }, '/api/update': {}, '/api/devices': [] };

/** The modules the notice shows itself with, if the page loaded them (every page has the dialog). @param {import('playwright-core').Page} page */
const partsLoaded = (page) => page.evaluate(() => performance.getEntriesByType('resource')
  .map((e) => new URL(e.name).pathname).filter((p) => /\/(install-job|kit\/display)\.js$/.test(p)));

describe('PawnIO notice', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: BOOT, files: FILES }); });
  after(() => h?.close());

  test('while PawnIO isn’t needed it stays hidden, and loads nothing more', async () => {
    const { page, problems, context, calls } = await h.page({
      api: { '/api/system/pawnio': { show: false, reasons: [], dependency: { ...DEP, state: 'ok' } } },
    });
    await page.goto(`${h.url}/`);
    for (let i = 0; i < 200 && calls.filter((c) => c.path === '/api/system/pawnio').length < 2; i++) await page.waitForTimeout(20);
    await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
    assert.deepEqual(await page.evaluate(() => ['all', 'aio'].map((id) => document.getElementById(id)?.hidden)), [true, true]);
    assert.deepEqual(await partsLoaded(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('when it is needed: why, for its kind of hardware; Install after the dialog; the install’s steps; a toast when it is done', async () => {
    /** @type {any} */
    let job = null;
    let installed = false;
    let down = false;
    const { page, problems, context, calls } = await h.page({
      api: {
        ...AFTER,
        '/api/system/pawnio': () => (down ? reply(503, { error: 'restarting' }) : installed
          ? { show: false, reasons: [], dependency: { ...DEP, state: 'ok', job } }
          : { show: true, reasons: REASONS, dependency: { ...DEP, job } }),
        'POST /api/system/install': () => {
          job = { state: 'running', step: 'downloading', method: 'direct', progress: 0.25, message: 'Downloading PawnIO 2.0.0…' };
          return { ok: true, job };
        },
      },
    });
    await page.goto(`${h.url}/`);
    await until(page, () => ['all', 'aio'].every((id) => document.getElementById(id)?.hidden === false));
    const all = page.locator('#all');
    const aio = page.locator('#aio');
    // Every reason in Devices' notice; the cooler's alone in Fan control's.
    assert.match(await all.innerText(), /Galahad II LCD[\s\S]*SMBus/);
    assert.match(await aio.innerText(), /Galahad II LCD/);
    assert.doesNotMatch(await aio.innerText(), /SMBus/);
    assert.equal(await aio.getByRole('link', { name: 'Components' }).getAttribute('href'), '#/settings/pc/dependencies');

    // Install asks first: Cancel does nothing.
    const dialog = page.getByRole('dialog');
    await aio.getByRole('button', { name: 'Install PawnIO' }).click();
    assert.match(await dialog.innerText(), /maker’s own installer for PawnIO \(version 2\.0\.0\)[\s\S]*Candela uses it right away\./);
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await dialog.waitFor({ state: 'hidden' });
    assert.equal(calls.filter((c) => c.method !== 'GET').length, 0);
    await aio.getByRole('button', { name: 'Install PawnIO' }).click();
    await dialog.getByRole('button', { name: 'Install' }).click();
    await until(page, () => !!document.querySelector('#aio cd-steps'));
    assert.equal(await aio.locator('[aria-current="step"] .kit-step-label').innerText(), 'Download');
    assert.equal(await aio.getByRole('progressbar').getAttribute('aria-valuenow'), '25');
    assert.match(await aio.locator('.install-message').innerText(), /^Downloading PawnIO 2\.0\.0/);

    // A look that fails meanwhile (the service restarting) doesn't end the looking.
    down = true;
    await page.waitForTimeout(1800);
    down = false;
    // Done: the next look (every 1.5 s while it installs) says so in a toast, and the notice goes.
    job = { state: 'done', step: null, method: 'direct', message: 'PawnIO 2.0.0 is installed.' };
    installed = true;
    await until(page, () => document.getElementById('aio')?.hidden === true, undefined, 6000);
    await page.locator('cd-toast', { hasText: 'PawnIO 2.0.0 is installed.' }).waitFor();
    assert.deepEqual(calls.filter((c) => c.method !== 'GET').map((c) => `${c.method} ${c.path} ${JSON.stringify(c.body)}`), ['POST /api/system/install {"id":"pawnio"}']);
    assert.deepEqual(problems.filter((p) => !/503/.test(String(p))), []);
    await context.close();
  });
});
