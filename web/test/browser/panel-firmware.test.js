// The X870E Extreme panel's firmware dialogs, in the whole website: the
// downloads (ASUS's 0109 and the community's tools) go out only when their
// button is pressed, say what they contact, show progress and then the saved
// file with its checksum, or why they failed in plain words; Restore can use
// ASUS's file as Candela downloaded it; on Windows with the bundled patcher the
// streaming firmware is made and flashed in one go, after the confirmations; and
// the Glacial's panel gets one line instead of any of it.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, start } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();
const DL = '/api/lcd/firmware/downloads';

/** A screen of `GET /api/lcds`. @param {string} id @param {string} name @param {any} [more] */
const screen = (id, name, more = {}) => ({
  id, name, source: 'hid', enabled: true, device: null, device_off: false, experimental: true,
  info: { id, name, vendor: 'ASUS', driver: 'asus_rog_lcd', width: 720, height: 1280 }, capabilities: {}, status: { state: 'running' },
  settings: { mode: 'wallpaper' }, modes: ['wallpaper'], default_mode: 'wallpaper', firmware_update: false, ...more,
});
const EXTREME = screen('asus_rog_lcd:0b05:1c83:SER1', 'ROG Crosshair X870E Extreme LCD', { firmware_update: true });
const GLACIAL = screen('asus_rog_lcd:0b05:1d93:GL1', 'ROG Crosshair X870E Glacial LCD');

/** The Extreme's panel out of the record of streaming firmware; `mode`: what was chosen for it. @param {string} mode */
const unrecorded = (mode) => ({
  ...EXTREME,
  capabilities: { live: null, brightness: true, hw_monitor: null, builtin_wallpapers: 6, notes: [] },
  modes: ['hardware_monitor', 'wallpaper', 'animation', 'off'], default_mode: 'hardware_monitor', mode_now: mode === 'dashboard' ? 'hardware_monitor' : mode, suits: 'tall',
  unavailable_modes: [{ mode: 'dashboard', needs: 'streaming_firmware', text: mode === 'dashboard' ? 'No record.' : null, max_fps: 4, default_fps: 3 }],
  settings: { mode, layout: { name: 'Mine', elements: [] }, fps: 4, zoom: 120, text_size: 100, brightness: 60, wallpaper: 0, rules: [] },
  status: { state: 'running', error: mode === 'dashboard' ? 'No record.' : null },
});

const SOURCES = {
  tool: { releases: 'https://github.com/FireRat666/X870E-LCD-Tool/releases', contacts: ['api.github.com', 'github.com', 'objects.githubusercontent.com', 'release-assets.githubusercontent.com'] },
  asus_0109: { url: 'https://dlcdnets.asus.com/x.zip', contacts: ['dlcdnets.asus.com'] },
};
const FOLDER = '/home/me/.config/candela/downloads';

/** A download job. @param {string} what @param {any} more */
const job = (what, more) => ({
  id: 1, what, state: 'running', stage: 'downloading', contacts: (SOURCES[/** @type {'tool'} */ (what)] || SOURCES.asus_0109).contacts,
  received: 0, total: null, version: null, prerelease: false, name: null, path: null, sha256: null, checked: null,
  release: null, problem: null, error: null, ...more,
});

/**
 * The pretend service with the Extreme's and the Glacial's panels; `script[what]`
 * lists the jobs `GET` answers one after another once that download started (the
 * last one stays).
 * @param {Record<string, any[]>} script
 * @param {{ platform?: any, patcher?: any, more?: Record<string, unknown> }} [opts]
 */
function service(script, opts = {}) {
  /** @type {Record<string, number>} */
  const seen = {};
  /** @type {Record<string, any>} */
  const jobs = { tool: null, asus_0109: null, patched_0109: null };
  return pretend({
    '/api/lcds': [EXTREME, GLACIAL],
    '/api/signals': { catalog: [], sensors: [], signals: {} },
    '/api/lcd/firmware': { panels: [], job: null },
    [`GET ${DL}`]: () => {
      for (const what of Object.keys(jobs)) {
        if (jobs[what] && script[what]) {
          const n = Math.min(seen[what] ?? 0, script[what].length - 1);
          jobs[what] = script[what][n];
          seen[what] = n + 1;
        }
      }
      return {
        folder: FOLDER, folder_exists: true, platform: opts.platform || { os: 'linux', arch: 'x86_64' }, sources: SOURCES,
        patcher: opts.patcher || { bundled: false, problem: 'not_this_system' }, saved: { asus_0109: null }, jobs,
      };
    },
    [`POST ${DL}`]: (/** @type {{ body: any }} */ { body }) => {
      jobs[body.what] = job(body.what, { stage: body.what === 'tool' ? 'asking' : 'downloading' });
      return reply(202, jobs[body.what]);
    },
    [`POST ${DL}/open`]: { opened: FOLDER },
    'POST /api/lcd/firmware/flash': reply(409, { error: 'Panel firmware updates need the ASUS ROG motherboard screens module and experimental drivers turned on.' }),
    ...opts.more,
  });
}

const TARBALL = 'x870e-lcd-tools-linux-x86_64-add-glacial-support.tar.gz';
const TOOL_DONE = job('tool', {
  state: 'done', stage: 'done', received: 19_795_591, total: 19_795_591, version: 'v0.1.1-RC2', prerelease: true, name: TARBALL,
  path: `${FOLDER}/${TARBALL}`, sha256: '5b0db9165a067357005cb9241e736321749adbc5dd8ed11e56020c90d5fe42d2',
  checked: `Matches the SHA-256 in ${TARBALL}.sha256, published with the release.`,
  release: 'https://github.com/FireRat666/X870E-LCD-Tool/releases/tag/v0.1.1-RC2',
});
const ASUS_DONE = job('asus_0109', {
  state: 'done', stage: 'done', received: 1_111_041, total: 1_111_041, version: '0109', name: 'ALDR4-S7R7-0109.bin',
  path: `${FOLDER}/ALDR4-S7R7-0109.bin`, sha256: 'c65c8a73ed1234289975c0fb0c1128c2d4daa397306754365319c75df72897f9',
  checked: 'ASUS’s package matches the SHA-256 ASUS publishes, and the image in it is ASUS’s firmware 0109.',
});

/** Opens the Extreme panel's Screen tab and one of its firmware dialogs. @param {import('playwright-core').Page} page @param {string} url @param {string} action */
async function openDialog(page, url, action) {
  await page.goto(`${url}/#/devices/${encodeURIComponent(EXTREME.id)}/screen`);
  await shows(page, 'devices');
  const card = page.locator(`cd-device-detail .lcd-card[data-lcd="${EXTREME.id}"]`);
  await card.waitFor({ timeout: 8000 });
  await page.getByRole('button', { name: action }).click();
  const dlg = page.getByRole('dialog');
  await dlg.waitFor();
  return dlg;
}

describe('panel firmware downloads', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('the streaming dialog: the steps, nothing sent before a press, then progress, the saved file and Open folder', async () => {
    const api = service({
      tool: [job('tool', { stage: 'asking' }), job('tool', { received: 5_200_000, total: 19_795_591 }), job('tool', { received: 5_200_000, total: 19_795_591 }), TOOL_DONE],
      asus_0109: [job('asus_0109', { state: 'failed', stage: 'checking', problem: 'mismatch', error: 'The file from ASUS isn’t the one ASUS publishes (SHA-256 00…), so it was deleted and nothing was flashed.' })],
    });
    const { page, problems, context, calls } = await h.page({ width: 1440, height: 1000, api });
    await liveService(page);
    const dlg = await openDialog(page, h.url, 'Install streaming firmware…');
    const steps = dlg.getByRole('region', { name: 'Make the streaming firmware' });
    assert.equal(await steps.locator('ol > li').count(), 4);
    assert.equal(await steps.getByRole('link', { name: 'Releases on GitHub' }).getAttribute('href'), 'https://github.com/FireRat666/X870E-LCD-Tool/releases');
    await steps.getByText('Contacts dlcdnets.asus.com.').waitFor();
    await steps.getByText('Contacts api.github.com, github.com and GitHub’s download servers.').waitFor();
    assert.equal(await dlg.getByRole('button', { name: 'Choose the .bin file…' }).count(), 1, 'the file picker stays');
    assert.ok(!calls.some((c) => c.method === 'POST' && c.path.startsWith(DL)), 'nothing downloads by itself');

    // The community's tools: progress, then the file with its version and checksum.
    await steps.getByRole('button', { name: 'Download the latest release' }).click();
    await steps.locator('[data-download="tool"] cd-progress').first().waitFor();
    const tool = steps.locator('[data-download="tool"] [data-role="download-status"]');
    await tool.getByText(`Downloaded ${TARBALL}, v0.1.1-RC2 (pre-release).`).waitFor({ timeout: 8000 });
    const text = await tool.innerText();
    // The user's name in the path is blurred: another in its place.
    assert.match(text, new RegExp(`${FOLDER}/${TARBALL}`.replace(/[.]/g, '\\.').replace('/me/', '/\\w\\w/')));
    assert.match(text, /Matches the SHA-256 in .*\.sha256, published with the release/);
    assert.deepEqual(calls.filter((c) => c.method === 'POST' && c.path === DL).map((c) => c.body), [{ what: 'tool' }]);
    await tool.getByRole('button', { name: 'Open folder' }).click();
    for (let i = 0; i < 50 && !calls.some((c) => c.path === `${DL}/open`); i++) await page.waitForTimeout(50);
    assert.equal(calls.filter((c) => c.method === 'POST' && c.path === `${DL}/open`).length, 1);

    // ASUS's file that doesn't match: deleted, said plainly, with ASUS's page.
    await steps.getByRole('button', { name: 'Download from ASUS' }).click();
    const asus = steps.locator('[data-download="asus_0109"] [data-role="download-status"]');
    await asus.getByText('The checksum didn’t match: the file was deleted and nothing was flashed.').waitFor({ timeout: 8000 });
    assert.equal(await asus.getByRole('link', { name: 'Open ASUS’s support page' }).count(), 1);
    assert.ok(await dlg.getByRole('button', { name: 'Install streaming firmware' }).isDisabled(), 'nothing to install from a download');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a release with nothing for this PC says so and shows the releases page', async () => {
    const api = service({
      tool: [job('tool', {
        state: 'failed', stage: 'asking', problem: 'no_asset', release: 'https://github.com/FireRat666/X870E-LCD-Tool/releases',
        error: 'Release v0.1.1-RC2 has no download for Windows (x86_64). Its tools are published for Linux (x86_64) only; see the releases page for what there is.',
      })],
    });
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
    await liveService(page);
    const dlg = await openDialog(page, h.url, 'Install streaming firmware…');
    await dlg.getByRole('button', { name: 'Download the latest release' }).click();
    const tool = dlg.locator('[data-download="tool"] [data-role="download-status"]');
    await tool.getByText('Nothing to download for this PC.').waitFor({ timeout: 8000 });
    assert.match(await tool.innerText(), /no download for Windows \(x86_64\)/);
    assert.equal(await tool.getByRole('link', { name: 'Open the releases page' }).getAttribute('href'), 'https://github.com/FireRat666/X870E-LCD-Tool/releases');
    assert.equal(await tool.locator('.note.warn').count(), 1);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Restore: Download from ASUS, then the confirmed restore sends the downloaded file, not one picked', async () => {
    const api = service({ asus_0109: [job('asus_0109', { received: 500_000, total: 1_111_041 }), ASUS_DONE] });
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api });
    await liveService(page);
    const dlg = await openDialog(page, h.url, 'Restore ASUS firmware…');
    const restore = dlg.getByRole('button', { name: 'Restore ASUS firmware' });
    assert.ok(await restore.isDisabled());
    await dlg.getByRole('button', { name: 'Download from ASUS' }).click();
    await dlg.getByText('Downloaded ALDR4-S7R7-0109.bin.').waitFor({ timeout: 8000 });
    await dlg.getByText('Restore uses this file from ASUS.', { exact: false }).waitFor();
    assert.ok(await restore.isDisabled(), 'the warning still needs confirming');
    await dlg.getByText('I understand: this rewrites the panel’s firmware.').click();
    assert.ok(!(await restore.isDisabled()));
    await restore.click();
    await dlg.getByText('Not started.', { exact: false }).waitFor();
    const flash = calls.filter((c) => c.method === 'POST' && c.path === '/api/lcd/firmware/flash');
    assert.equal(flash.length, 1);
    assert.deepEqual(flash[0].body, { confirm: true, custom_firmware: false, downloaded: 'asus_0109', lcd: EXTREME.id });
    assert.deepEqual(real(problems).filter((p) => !/status of 409/.test(p)), []);
    await context.close();
  });

  test('Windows with the bundled patcher: the credit by the button; making the file writes nothing, the panel only after both boxes and Install', async () => {
    const patchedJob = (/** @type {any} */ more) => job('asus_0109', { what: 'patched_0109', ...more });
    const MADE = patchedJob({
      state: 'done', stage: 'done', name: 'ALDR4-S7R7-patched-0109.bin', path: `${FOLDER}/ALDR4-S7R7-patched-0109.bin`,
      sha256: '6b7311dd6bd1a93ef5a6dc6aeb6a1e3eded260316699782b797dc4f461e4483b',
    });
    const flashJob = (/** @type {any} */ more) => ({
      id: 3, kind: 'patched_0109', lcd: EXTREME.id, state: 'running', stage: 'writing', chunks_done: 900, chunks_total: 2047,
      error: null, erased: false, next: null, ...more,
    });
    let flashed = 0;
    const api = service({
      patched_0109: [
        patchedJob({ stage: 'downloading', received: 500_000, total: 1_111_041 }),
        patchedJob({ stage: 'patching', received: 0, total: 8_384_512 }),
        patchedJob({ stage: 'verifying', received: 8_384_512, total: 8_384_512 }),
        MADE,
      ],
    }, {
      platform: { os: 'windows', arch: 'x86_64' },
      patcher: { bundled: true, program: 'C:\\Program Files\\Candela\\x870e-lcd-patcher.exe', problem: null },
      more: {
        'POST /api/lcd/firmware/flash': () => { flashed += 1; return reply(202, flashJob({ stage: 'starting', chunks_done: 0 })); },
        '/api/lcd/firmware': () => ({ panels: [], job: flashed ? flashJob({ state: 'done', stage: 'done', chunks_done: 2047 }) : null }),
      },
    });
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 1000, api });
    await liveService(page);
    const dlg = await openDialog(page, h.url, 'Install streaming firmware…');
    const go = dlg.getByRole('button', { name: 'Download ASUS 0109, patch with X870E-LCD-Tool, check' });
    await go.waitFor({ timeout: 8000 });
    // The credit, in the dialog's normal text right by the button, with the project's link.
    const credit = dlg.locator('[data-role="credit"]');
    assert.match(await credit.innerText(), /made by X870E-LCD-Tool, FireRat666’s project \(GPL-3\.0\)\. Candela runs their patcher unchanged/);
    assert.equal(await credit.getByRole('link', { name: 'X870E-LCD-Tool' }).getAttribute('href'), 'https://github.com/FireRat666/X870E-LCD-Tool');
    assert.ok(!(await credit.evaluate((el) => el.classList.contains('help'))), 'not small print');
    // The steps by hand are gone; a file made elsewhere can still be picked.
    assert.equal(await dlg.getByRole('region', { name: 'Make the streaming firmware' }).count(), 0);
    assert.equal(await dlg.getByRole('button', { name: 'Choose the .bin file…' }).count(), 1);
    // Making the file needs no confirmation and writes nothing to the panel.
    const install = dlg.getByRole('button', { name: 'Install streaming firmware', exact: true });
    assert.ok(!(await go.isDisabled()));
    assert.ok(!calls.some((c) => c.method === 'POST'), 'nothing sent before the press');
    await go.click();
    const steps = dlg.locator('.fw-auto-steps li');
    await dlg.locator('.fw-auto-steps li[data-step="patch"][data-state="running"]').waitFor({ timeout: 8000 });
    await dlg.locator('.fw-auto-steps li[data-step="check"][data-state="done"]').waitFor({ timeout: 8000 });
    assert.deepEqual(await steps.evaluateAll((els) => els.map((e) => /** @type {HTMLElement} */ (e).dataset.state)), ['done', 'done', 'done']);
    await dlg.getByText('Ready to install', { exact: false }).waitFor();
    assert.match(await dlg.locator('[data-role="auto-status"]').innerText(), /6b7311dd6bd1a93ef5a6dc6aeb6a1e3eded260316699782b797dc4f461e4483b/);
    assert.ok(!calls.some((c) => c.path === '/api/lcd/firmware/flash'), 'made, not flashed');
    // The warning doesn't promise the way back, and names ASUS's warranty.
    await dlg.getByText(/only one source says so and nobody has tested it\.$/).waitFor();
    await dlg.getByText('ASUS may refuse the warranty for a panel whose firmware was changed.').waitFor();
    // Writing waits for both confirmations and the Install button.
    assert.ok(await install.isDisabled());
    await dlg.getByText('I understand: this rewrites the panel’s firmware.').click();
    assert.ok(await install.isDisabled(), 'the third-party box too');
    await dlg.getByText('I install third-party firmware that Candela hasn’t tested, at my own risk.').click();
    assert.ok(!(await install.isDisabled()));
    assert.ok(!calls.some((c) => c.path === '/api/lcd/firmware/flash'), 'ticking the boxes writes nothing either');
    await install.click();
    await dlg.getByText('The streaming firmware is installed.').waitFor({ timeout: 8000 });
    const posts = calls.filter((c) => c.method === 'POST');
    assert.deepEqual(posts.map((c) => [c.path, c.body]), [
      [DL, { what: 'patched_0109' }],
      ['/api/lcd/firmware/flash', { confirm: true, custom_firmware: true, downloaded: 'patched_0109', lcd: EXTREME.id }],
    ]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Windows without the bundled patcher (a development build): it says so and keeps the steps', async () => {
    const api = service({}, { platform: { os: 'windows', arch: 'x86_64' }, patcher: { bundled: false, problem: 'missing' } });
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
    await liveService(page);
    const dlg = await openDialog(page, h.url, 'Install streaming firmware…');
    await dlg.getByText('This Candela has no X870E-LCD-Tool patcher beside it', { exact: false }).waitFor({ timeout: 8000 });
    assert.equal(await dlg.getByRole('region', { name: 'Make the streaming firmware' }).count(), 1);
    assert.equal(await dlg.getByRole('button', { name: 'Download ASUS 0109, patch with X870E-LCD-Tool, check' }).count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the Glacial’s panel: one line and the community’s issue, no firmware or downloads', async () => {
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api: service({}) });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(GLACIAL.id)}/screen`);
    await shows(page, 'devices');
    const card = page.locator(`cd-device-detail .lcd-card[data-lcd="${GLACIAL.id}"]`);
    await card.waitFor({ timeout: 8000 });
    const line = page.locator('cd-device-detail [data-role="glacial-firmware"]');
    await line.waitFor();
    assert.match(await line.innerText(), /Live pictures need a firmware that exists only for the X870E Extreme’s panel/);
    assert.equal(await line.getByRole('link', { name: 'Follow the community’s issue' }).getAttribute('href'), 'https://github.com/FireRat666/X870E-LCD-Tool/issues/3');
    const detail = page.locator('cd-device-detail');
    for (const name of ['Install streaming firmware…', 'Restore ASUS firmware…', 'Download from ASUS', 'Download the latest release']) {
      assert.equal(await detail.getByRole('button', { name }).count(), 0, name);
    }
    assert.ok(!calls.some((c) => c.path.startsWith(DL)));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a dashboard the panel can’t show now stays chosen, in amber, with its settings and the way to fix it', async () => {
    let l = unrecorded('dashboard');
    /** @type {any[]} */
    const sent = [];
    const api = service({}, { more: {
      '/api/lcds': () => [l],
      [`GET /api/lcds/${encodeURIComponent(EXTREME.id)}`]: () => l,
      [`PATCH /api/lcds/${encodeURIComponent(EXTREME.id)}`]: (/** @type {{ body: any }} */ { body }) => {
        sent.push(body);
        l = { ...l, settings: { ...l.settings, ...body } };
        return l;
      },
    } });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(EXTREME.id)}/screen`);
    await shows(page, 'devices');
    const card = page.locator(`cd-device-detail .lcd-card[data-lcd="${EXTREME.id}"]`);
    const mode = card.locator('[data-role="mode"]');
    await mode.waitFor({ timeout: 8000 });
    assert.equal(await mode.inputValue(), 'dashboard');
    assert.equal(await mode.locator('option').first().innerText(), 'Dashboard', 'listed where it always is');
    const note = card.locator('[data-role="mode-needs"]');
    assert.equal(await note.locator('.note.warn span').first().innerText(), 'Needs the streaming firmware');
    assert.equal(await card.locator('.dev-error').isVisible(), false, 'said once');
    // The list and the header say it too, in the warning tone.
    const row = page.locator('cd-device-list .dv-group-sec.attention .dv-row');
    assert.match(await row.innerText(), /Needs the streaming firmware/);
    assert.equal(await row.locator('.dv-dot.warn').count(), 1);
    assert.equal(await page.locator('cd-page-header .dv-state-badge[tone="warn"]').innerText(), 'Needs a look');
    // Its settings are there and can be changed; only what changed is sent.
    assert.equal(await card.locator('[data-role="zoom"]').inputValue(), '120');
    await card.locator('[data-role="zoom"]').fill('90');
    await card.locator('[data-role="brightness"]').fill('40');
    for (let i = 0; i < 50 && sent.length < 2; i++) await page.waitForTimeout(100);
    assert.deepEqual(sent.reduce((a, b) => ({ ...a, ...b }), {}), { zoom: 90, brightness: 40 }, 'the fallback is never written');
    assert.equal(await mode.inputValue(), 'dashboard');
    await note.getByRole('button', { name: 'Install streaming firmware…' }).click();
    await page.locator('dialog[open]').waitFor();
    assert.match(await page.locator('dialog[open]').innerText(), /streaming firmware/i);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a panel where the dashboard was never chosen offers it with what it needs, and is no trouble', async () => {
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api: service({}, { more: { '/api/lcds': [unrecorded('wallpaper')] } }) });
    await liveService(page);
    await page.goto(`${h.url}/#/devices/${encodeURIComponent(EXTREME.id)}/screen`);
    await shows(page, 'devices');
    const card = page.locator(`cd-device-detail .lcd-card[data-lcd="${EXTREME.id}"]`);
    await card.locator('[data-role="mode"]').waitFor({ timeout: 8000 });
    assert.equal(await card.locator('[data-role="mode"]').inputValue(), 'wallpaper');
    assert.equal(await card.locator('[data-role="mode"] option[value="dashboard"]').isDisabled(), false);
    assert.equal(await card.locator('[data-role="mode-needs"] .note.warn span').first().innerText(), 'Dashboard: Needs the streaming firmware');
    assert.equal(await page.locator('cd-device-list .dv-group-sec.attention').count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
