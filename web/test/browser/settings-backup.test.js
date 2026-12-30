// Settings › General › Backup in a browser (pages/settings/backup.js): the
// export with and without passwords, a setup file read and its parts ticked and
// applied in its side sheet, the backups' side sheet: listed, restored, backed
// up by hand, downloaded and deleted; and another computer. (A profile file's
// import is the Profiles page's: profiles.test.js.)
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { BACKUP_NOW, service } from './settings-service.js';

const skip = await skipReason();
const BOOT = '/test/browser/settings-boot.js';
/** The side sheet open. */
const OPEN = 'cd-sheet.st-sheet dialog:popover-open';

/** Opens General, or a side sheet of it, and waits for its cards. @param {import('playwright-core').Page} page @param {string} base @param {string} [sheet] */
async function openGeneral(page, base, sheet = '') {
  await page.goto(`${base}/#/settings/general${sheet ? `/${sheet}` : ''}`);
  await page.waitForSelector(sheet ? OPEN : '.st-board #setting-setup-export', { timeout: 8000 });
  await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
}

/** The text of the newest toast. @param {import('playwright-core').Page} page */
const lastToast = (page) => page.locator('cd-toast:not(.out)').last().innerText();

const SETUP_FILE = { name: 'Candela-setup-2026-12-19.candela-setup', mimeType: 'application/zip', buffer: Buffer.from('PK\u0003\u0004 a setup') };

describe('Settings › General › Backup', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: BOOT }); });
  after(() => h?.close());

  test('the row says the newest backup; its sheet lists them, why and how big each is, and says how many are kept', async () => {
    const { api } = service();
    /** @type {(() => void)[]} */
    const held = [];
    const list = /** @type {Function} */ (api['GET /api/setup/backups']);
    api['GET /api/setup/backups'] = (/** @type {any} */ o) => new Promise((ok) => { held.push(() => ok(list(o))); });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await openGeneral(page, h.url);
    const row = page.locator('#setting-setup-backups');
    assert.match(await row.innerText(), /Loading/);
    const top = () => page.evaluate(() => document.querySelector('#setting-setup-export')?.getBoundingClientRect().top);
    const was = await top();
    await row.locator('.st-open').click();
    await page.waitForSelector(OPEN);
    assert.match(await page.locator('[data-role="backups"]').innerText(), /Loading/);
    while (held.length) held.shift()?.();
    await until(page, () => document.querySelectorAll('[data-role="backups"] cd-item').length === 3);
    assert.equal(await top(), was, 'nothing moved when the list came');
    assert.doesNotMatch(await row.innerText(), /Loading/);
    const rows = await page.locator('[data-role="backups"] cd-item').evaluateAll((items) => items.map((i) => /** @type {any} */ (i).description));
    assert.deepEqual(rows, ['2.3 MB · Before the update to 0.1.20 · with passwords', '2.2 MB · By hand · with passwords', '859 kB · Before an import · with passwords']);
    assert.match(await row.locator('cd-help').evaluate((x) => /** @type {any} */ (x).text), /The newest 10 are kept, 256 MB at most/);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('export: without passwords unless switched on, which says what that means; what the file left out is said', async () => {
    const { api, state } = service();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
    await openGeneral(page, h.url);
    const exportButton = page.locator('#setting-setup-export').getByRole('button', { name: 'Export', exact: true });
    let download = page.waitForEvent('download');
    await exportButton.click();
    assert.equal((await download).suggestedFilename(), 'Candela-setup-2026-12-20.candela-setup');
    assert.deepEqual(state.setup.exports, [false]);
    await page.locator('cd-toast').getByText('Not in the file: the picture Big (it is larger than 16 MB)').waitFor();
    assert.equal(await page.locator('#setting-setup-secrets .st-aside').count(), 0);
    await page.locator('#setting-setup-secrets').getByRole('switch').click();
    assert.equal(await page.locator('#setting-setup-secrets .st-aside[data-tone="warn"]').count(), 1);
    assert.match(await page.locator('#setting-setup-secrets cd-help').evaluate((x) => /** @type {any} */ (x).text), /Anyone with this file can pair with Candela/);
    download = page.waitForEvent('download');
    await exportButton.click();
    await download;
    assert.deepEqual(state.setup.exports, [false, true]);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('import: read, the parts ticked as they should be, applied, and what it did said', async () => {
    const { api, state } = service();
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api });
    await openGeneral(page, h.url);
    await page.locator('.st-board .settings-setup-file').setInputFiles(SETUP_FILE);
    const review = page.locator(`${OPEN} [data-role="setup-review"]`);
    await review.waitFor();
    assert.equal(await page.evaluate(() => location.hash), '#/settings/general/setup-review');
    const text = await review.innerText();
    assert.match(text, /From Candela-setup-2026-12-19\.candela-setup/);
    assert.match(text, /on OLD-PC with Candela 0\.1\.19/);
    assert.match(text, /Not in it: the pairing code other computers use and the GitHub token for updates\. This PC keeps its own\./);
    const parts = await review.locator('cd-item').evaluateAll((items) => items.map((i) => ({
      id: i.getAttribute('data-setup-part'),
      ticked: /** @type {any} */ (i.querySelector('cd-checkbox')).checked,
      disabled: /** @type {any} */ (i.querySelector('cd-checkbox')).disabled,
      status: /** @type {any} */ (i).status,
    })));
    const of = (/** @type {string} */ id) => parts.find((p) => p.id === id);
    assert.equal(parts.length, 13);
    assert.deepEqual(of('profiles'), { id: 'profiles', ticked: true, disabled: false, status: 'Not on this PC: Commander Pro. Kept for when it’s there.' });
    assert.deepEqual(of('lighting'), { id: 'lighting', ticked: false, disabled: false, status: '' }, 'the same as here: not ticked');
    assert.deepEqual(of('fans'), { id: 'fans', ticked: false, disabled: true, status: 'Can’t be applied: two fan curves have the id "c1"' });
    assert.equal(of('connections')?.status, 'Pair again or enter the password again here: Shapes');
    assert.equal(of('settings')?.status, 'Part of it takes effect when Candela starts again.');
    assert.match(await review.locator('cd-item[data-setup-part="profiles"]').innerText(), /In the file: 3 profiles \(Default, Movie, Night\) · 1 auto-profile rule \(Night\) · Replaces: 2 profiles \(Default, Movie\)/);

    // Untick Appearance, then apply.
    await review.getByRole('checkbox', { name: 'Apply Appearance' }).click();
    await review.getByRole('button', { name: 'Apply' }).click();
    const note = page.locator(`${OPEN} cd-note`);
    await note.waitFor();
    assert.deepEqual(state.setup.applied, [{ why: 'before_import', parts: ['profiles', 'devices', 'screens', 'connections', 'settings'] }]);
    assert.match(await note.innerText(), /^Applied Profiles, Devices and drivers, Screens, OpenRGB, network lights and Home Assistant, and Start-up, updates, hotkeys, keyboard layouts and tray\. The setup before is kept as a backup \(Candela-setup-2026-12-20-150500-before-import\.candela-setup\)\. Start-up, updates, hotkeys, keyboard layouts and tray: takes effect when Candela starts again\.$/);
    assert.equal(await review.count(), 0, 'the parts are gone');
    assert.equal(calls.filter((c) => c.path === '/api/setup/backups').length, 2, 'the backups are asked for again');
    assert.deepEqual(calls.filter((c) => c.method === 'POST').map((c) => c.path), ['/api/setup/import/read', '/api/setup/import']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a backup: restored in two steps, made by hand, downloaded and deleted', async () => {
    const { api, state } = service();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
    await openGeneral(page, h.url, 'setup-backups');
    const rows = page.locator('[data-role="backups"] cd-item');
    await until(page, () => document.querySelectorAll('[data-role="backups"] cd-item').length === 3);

    await rows.nth(1).getByRole('button', { name: /^Restore…/ }).click();
    const review = page.locator(`${OPEN} [data-role="setup-review"]`);
    await review.waitFor();
    assert.match(await review.innerText(), /It holds passwords and pairing\./);
    // Cancel goes back to the list; the second step again.
    await review.getByRole('button', { name: 'Cancel' }).click();
    await rows.nth(1).getByRole('button', { name: /^Restore…/ }).click();
    assert.deepEqual(state.setup.applied, [], 'nothing applied before Apply');
    await review.getByRole('button', { name: 'Apply' }).click();
    await page.locator(`${OPEN} cd-note`).waitFor();
    assert.deepEqual(state.setup.applied.map((/** @type {any} */ a) => a.why), ['before_restore']);
    assert.ok(state.setup.applied[0].parts.includes('profiles') && !state.setup.applied[0].parts.includes('fans'));

    // From the row, the sheet closed; the backup is in the list when it opens again.
    await page.keyboard.press('Escape');
    await page.locator(OPEN).waitFor({ state: 'detached' });
    await page.locator('#setting-setup-backups').getByRole('button', { name: 'Back up now' }).click();
    await page.locator('#setting-setup-backups .st-open').click();
    await until(page, (n) => document.querySelector(`[data-backup="${n}"]`) !== null, BACKUP_NOW);
    assert.match(await lastToast(page), /Backed up as Candela-setup-2026-12-20-150000-by-hand/);

    const download = page.waitForEvent('download');
    await page.locator(`[data-backup="${BACKUP_NOW}"]`).getByRole('button', { name: /^Download / }).click();
    await download;

    await page.locator(`[data-backup="${BACKUP_NOW}"]`).getByRole('button', { name: /^Delete / }).click();
    const dialog = page.locator('cd-dialog dialog[open]');
    assert.match(await dialog.innerText(), /By hand/);
    await dialog.getByRole('button', { name: 'Delete' }).click();
    await until(page, (n) => document.querySelector(`[data-backup="${n}"]`) === null, BACKUP_NOW);
    assert.ok(!state.setup.backups.some((/** @type {any} */ b) => b.name === BACKUP_NOW));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('another computer: the card says why, sends nothing and asks for no backups', async () => {
    const { api } = service({ here: false });
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api });
    await openGeneral(page, h.url);
    const card = page.locator('cd-card', { has: page.locator('#setting-setup-export') });
    assert.match(await card.innerText(), /Only on the PC Candela runs on/);
    for (const row of ['export', 'import', 'backups']) assert.equal(await page.locator(`#setting-setup-${row} .kit-setrow-ctl button`).last().isDisabled(), true, row);
    assert.equal(await page.locator('#setting-setup-backups a').count(), 0, 'no sheet to open');
    assert.equal(calls.filter((c) => c.path.startsWith('/api/setup')).length, 0);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('dark at 1920: an import’s sheet, every control named', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1920, height: 1080, api, scheme: 'dark' });
    await openGeneral(page, h.url);
    await page.locator('.st-board .settings-setup-file').setInputFiles(SETUP_FILE);
    await page.locator('[data-role="setup-review"]').waitFor();
    assert.deepEqual(await unnamedControls(page), []);
    const wide = await page.locator('[data-role="setup-review"] cd-item').first().evaluate((el) => el.scrollWidth <= el.clientWidth + 1);
    assert.ok(wide, 'nothing runs out of its row');
    assert.deepEqual(problems, []);
    await context.close();
  });
});
