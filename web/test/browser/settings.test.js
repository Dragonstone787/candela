// The Settings page (pages/settings.js and pages/settings/*.js) in a browser:
// seven tabs, each a board of cards on one screen; a change sent at once with
// Undo, the settings that wait for Apply and say what it restarts, another
// computer, the search and its links, every address the settings ever had, the
// side sheets with Back, Escape and the focus, what a tab asks the service for,
// and the layout from a phone to 3840 px.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { packProblems, reply, skipReason, start, unnamedControls, until } from './harness.js';
import { changes, service } from './settings-service.js';
import { CATEGORIES, SETTINGS, settingOn } from '../../js/pages/settings/search-index.js';

const skip = await skipReason();
const BOOT = '/test/browser/settings-boot.js';

/**
 * Opens an address of the Settings page and waits until the tab has drawn its cards.
 * @param {import('playwright-core').Page} page @param {string} base @param {string} id @param {string} [hash]
 */
async function openTab(page, base, id, hash = `#/settings/${id}`) {
  await page.goto(`${base}/${hash}`);
  await tabShown(page, id);
}

/** Waits until a tab shows its cards and is the one marked. @param {import('playwright-core').Page} page @param {string} id */
async function tabShown(page, id) {
  await until(page, (x) => document.querySelector('.st-head cd-tabs [aria-current="page"]')?.getAttribute('href') === `#/settings/${x}`
    && !!document.querySelector(x === 'appearance' ? 'cd-appearance-settings cd-card' : '.st-page > .st-board > cd-card'), id);
  // The packed grid places its cards once they have drawn.
  await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
}

/** Clicks Undo in the newest toast (one whose Undo was used fades out for a moment). @param {import('playwright-core').Page} page */
const undo = (page) => page.locator('cd-toast:not(.out)').getByRole('button', { name: 'Undo' }).click();

/** The text of Apply's line in the head of the card a row is in. @param {import('playwright-core').Page} page @param {string} row */
const applyLine = (page, row) => page.locator('cd-card', { has: page.locator(`#setting-${row}`) }).locator('.st-apply');

/** What the page asked the service for, by path. @param {{ method: string, path: string }[]} calls */
const asked = (calls) => new Set(calls.filter((c) => c.method === 'GET').map((c) => c.path.split('?')[0]));

/** Every row id Settings had before the five tabs (2026-12-21), by its category then; `stream-deck-setup` was a part of a row. */
const BEFORE = /** @type {Record<string, string>} */ ({
  general: 'language bind fps pairing pairing-link local-token notifications setup-export setup-secrets setup-import setup-backups',
  appearance: 'scheme theme theme-parts contrast theme-import density accent theme-lighting custom-css reset',
  system: 'autostart tray-icon open-window startup-delay admin gpu-start-switch tray-temps tray-values tray-icon-value dependencies programs',
  devices: 'demo hid experimental hold-in-games openrgb show-rate',
  lighting: 'profile-fade profile-files profile-import idle idle-locked capture capture-fps screens',
  sensors: 'hwmon nvml gpu-counters system-load pawnio-cpu hwinfo lhm wireview graphics-cards wireview-port asus-power',
  quick: 'hotkeys stream-deck stream-deck-setup',
  'home-assistant': 'mqtt mqtt-broker mqtt-login mqtt-tls mqtt-control mqtt-sensors mqtt-interval mqtt-names mqtt-node mqtt-prefix mqtt-shared',
  developer: 'debug-log console log-file recent-log config-file adapters-folder adapters diagnostics threads',
  updates: 'version update-check auto-install token repo channel about-version quit',
});
/** Where they are now: the tab, or an address on another page. */
const NOW = /** @type {Record<string, string>} */ ({
  general: 'language notifications setup-export setup-secrets setup-import setup-backups autostart tray-icon open-window startup-delay admin tray-temps tray-values tray-icon-value about-version quit',
  appearance: BEFORE.appearance,
  pc: 'fps dependencies programs demo hid hold-in-games profile-fade idle idle-locked idle-screens capture capture-fps screens hwmon nvml gpu-counters system-load pawnio-cpu hwinfo lhm wireview wireview-port asus-power superio',
  connections: 'bind pairing pairing-link local-token openrgb stream-deck mqtt mqtt-broker mqtt-login mqtt-tls mqtt-control mqtt-sensors mqtt-interval mqtt-names mqtt-node mqtt-prefix mqtt-shared',
  updates: 'version update-check auto-install channel repo',
  expert: 'gpu-start-switch show-rate problem-report debug-log console log-file recent-log config-file adapters-folder adapters diagnostics threads',
  about: 'licence licence-texts',
});
const ELSEWHERE = /** @type {Record<string, string>} */ ({
  experimental: '#/modules/experimental', 'graphics-cards': '#/monitor/cards', 'profile-files': '#/profiles', 'profile-import': '#/profiles', hotkeys: '#/keyboard',
});
/** Rows of BEFORE that are a part of another now, or gone with their place taken by another. */
const MERGED_INTO = /** @type {Record<string, string>} */ ({ 'stream-deck-setup': 'stream-deck', token: 'repo' });
/** The address a row of BEFORE has now. @param {string} id */
function nowAt(id) {
  if (ELSEWHERE[id]) return ELSEWHERE[id];
  const row = MERGED_INTO[id] ?? id;
  const tab = Object.keys(NOW).find((x) => NOW[x].split(' ').includes(row));
  assert.ok(tab, `${id} has a place now`);
  return `#/settings/${tab}/${row}`;
}

/** The pages Settings' addresses lead to: this test's entry has none of them. @param {import('playwright-core').Page} page */
const otherPages = (page) => page.evaluate(async () => {
  const { PAGES } = await import('/js/core.js');
  for (const name of ['modules', 'monitor', 'profiles', 'games', 'audio', 'keyboard']) PAGES[name] ??= { title: name, mount() {}, unmount() {} };
});

describe('Settings', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: BOOT }); });
  after(() => h?.close());

  test('seven tabs in the page head, each a board of cards of equal width, every control named, no errors; nothing the service has today counts as unknown', async () => {
    const { api } = service({ settings: { tailscale: false } });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    for (const c of CATEGORIES) {
      await openTab(page, h.url, c.id);
      const r = await page.evaluate(() => {
        const page_ = /** @type {HTMLElement} */ (document.querySelector('.st-page'));
        const cards = [...page_.querySelectorAll('cd-card')].filter((card) => !card.closest('cd-dialog, cd-sheet'));
        const widths = new Set(cards.filter((x) => !x.hasAttribute('data-wide') && !x.matches('.st-wide, .settings-wide')).map((x) => Math.round(x.getBoundingClientRect().width)));
        return {
          tabs: [...document.querySelectorAll('.st-head cd-tabs a')].map((a) => a.textContent?.trim()),
          loose: cards.filter((card) => !card.closest('cd-grid')).length,
          widths: widths.size,
        };
      });
      assert.deepEqual(r, { tabs: ['General', 'Appearance', 'This PC', 'Connections', 'Updates', 'Expert', 'About'], loose: 0, widths: 1 }, c.id);
      assert.deepEqual(await page.locator('[id^="setting-other-"], [id^="setting-sensors-"]').evaluateAll((l) => l.map((x) => x.id)), [], c.id);
      assert.deepEqual(await unnamedControls(page), [], c.id);
      assert.deepEqual(await packProblems(page), [], c.id);
    }
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('at 1440 × 900 no tab scrolls, no row is over 40 px and no name is cut; three columns from 1920', async () => {
    for (const [width, height] of [[1440, 900], [1920, 1080]]) {
      const { api, state } = service({ settings: { tailscale: true } });
      state.pairing.tailscale = { installed: true, connected: true, error: null };
      const { page, context } = await h.page({ width, height, api });
      for (const c of CATEGORIES) {
        await openTab(page, h.url, c.id);
        await page.waitForTimeout(300);
        const r = await page.evaluate(() => ({
          over: document.documentElement.scrollHeight - window.innerHeight,
          tall: [...document.querySelectorAll('.st-page cd-setting-row')].filter((x) => x.getBoundingClientRect().height > 40.5).map((x) => x.id),
          cut: [...document.querySelectorAll('.st-page cd-setting-row .kit-setrow-name, .st-page cd-setting-row .kit-setrow-heading')]
            .filter((x) => x.scrollWidth > x.clientWidth + 1).map((x) => x.textContent?.trim()),
          columns: new Set([...document.querySelectorAll('.st-page cd-grid > cd-card')].map((x) => Math.round(x.getBoundingClientRect().left))).size,
        }));
        assert.ok(r.over <= 0, `${width} px, ${c.id}: scrolls by ${r.over} px`);
        assert.deepEqual(r.tall, [], `${width} px, ${c.id}: rows over 40 px`);
        assert.deepEqual(r.cut, [], `${width} px, ${c.id}: names cut`);
        if (c.id !== 'appearance') assert.equal(r.columns, width >= 1920 ? 3 : 2, `${width} px, ${c.id}: columns`);
      }
      await context.close();
    }
  });

  test('a change is sent at once, its row says so, and Undo puts it back', async () => {
    const { api, state } = service();
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api });
    await openTab(page, h.url, 'pc');
    const fps = page.locator('#setting-fps input');
    await fps.fill('90');
    await fps.press('Enter');
    await until(page, () => document.querySelector('#setting-fps')?.getAttribute('state') === 'saved');
    assert.deepEqual(changes(calls), ['PATCH /api/settings {"fps":90}']);
    assert.equal(state.settings.fps, 90);
    await undo(page);
    await until(page, () => /** @type {HTMLInputElement} */ (document.querySelector('#setting-fps input'))?.value === '60');
    assert.deepEqual(changes(calls), ['PATCH /api/settings {"fps":90}', 'PATCH /api/settings {"fps":60}']);
    assert.equal(state.settings.fps, 60);

    // A switch.
    const demo = page.getByRole('switch', { name: 'Demo devices' });
    assert.equal(await demo.isChecked(), true);
    await demo.click();
    await until(page, () => document.querySelector('#setting-demo')?.getAttribute('state') === 'saved');
    assert.equal(state.settings.demo, false);
    await undo(page);
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('#setting-demo cd-switch input'))?.checked === true);
    assert.equal(state.settings.demo, true);

    // What the service refuses: the row says why, and the value goes back.
    api['PATCH /api/settings'] = () => reply(400, { error: 'fps is out of range' });
    await fps.fill('250');
    await fps.press('Enter');
    await until(page, () => document.querySelector('#setting-fps')?.getAttribute('state') === 'failed');
    assert.match(await page.locator('#setting-fps').innerText(), /Not saved: fps is out of range/);
    await until(page, () => /** @type {HTMLInputElement} */ (document.querySelector('#setting-fps input'))?.value === '60');
    assert.equal(state.settings.fps, 60);
    // The browser says the service answered 400; nothing else went wrong.
    assert.deepEqual(problems.filter((p) => !/status of 400/.test(p)), []);
    await context.close();
  });

  test('“LCD screens too” sends the LCD screens’ part of the idle rules at once, with Undo; an older service has no such row', async () => {
    const { api, state } = service();
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    await openTab(page, h.url, 'pc');
    const screens = page.getByRole('switch', { name: 'LCD screens too' });
    assert.equal(await screens.isChecked(), true);
    await screens.click();
    await until(page, () => document.querySelector('#setting-idle-screens')?.getAttribute('state') === 'saved');
    assert.deepEqual(changes(calls), ['PATCH /api/idle {"screens":false}']);
    assert.equal(state.idle.screens, false);
    await undo(page);
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('#setting-idle-screens cd-switch input'))?.checked === true);
    assert.deepEqual(changes(calls).at(-1), 'PATCH /api/idle {"screens":true}');
    assert.equal(state.idle.screens, true);
    assert.deepEqual(problems, []);
    await context.close();

    const older = service();
    delete older.state.idle.screens;
    const old = await h.page({ width: 1600, height: 1000, api: older.api });
    await openTab(old.page, h.url, 'pc');
    await old.page.waitForSelector('#setting-idle-locked');
    assert.equal(await old.page.locator('#setting-idle-screens').count(), 0);
    assert.deepEqual(old.problems, []);
    await old.context.close();
  });

  test('“Look again” beside the WireView’s port tries again a port left alone, at once', async () => {
    const { api } = service({ settings: { optional_modules: ['wireview'] } });
    /** @type {any} */ (api)['POST /api/sensors/look-again'] = { ok: true };
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    await openTab(page, h.url, 'pc');
    await page.locator('#setting-wireview-port cd-button[label="Look again"] button').click();
    await until(page, () => /Looking for the WireView again/.test(document.body.textContent ?? ''));
    assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/api/sensors/look-again'));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('settings that restart part of the service wait for Apply in the card’s head, which says what it restarts; Cancel drops them', async () => {
    const { api, state } = service();
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    await openTab(page, h.url, 'pc');
    const tops = () => page.evaluate(() => [...document.querySelectorAll('.st-board cd-setting-row')].map((r) => Math.round(r.getBoundingClientRect().top)));
    const before_ = await tops();
    await page.getByRole('switch', { name: 'NVIDIA graphics' }).click();
    await page.waitForSelector('#setting-nvml[pending]');
    await page.getByRole('switch', { name: 'HWiNFO' }).click();
    await page.waitForSelector('#setting-hwinfo[pending]');
    assert.match(await applyLine(page, 'nvml').innerText(), /Restarts the hardware monitor/);
    assert.deepEqual(await tops(), before_, 'no row moves for Apply');
    assert.deepEqual(changes(calls), [], 'nothing sent before Apply');
    await applyLine(page, 'nvml').getByRole('button', { name: 'Apply' }).click();
    await until(page, () => !document.querySelector('cd-setting-row[pending]'));
    assert.deepEqual(changes(calls), ['PATCH /api/settings {"sensors":{"nvml":false,"hwinfo":false}}']);
    assert.equal(state.settings.sensors.nvml, false);
    await undo(page);
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('#setting-nvml cd-switch input'))?.checked === true);
    assert.deepEqual(changes(calls).at(-1), 'PATCH /api/settings {"sensors":{"nvml":true,"hwinfo":true}}');

    // Cancel: nothing sent, the switch as it was.
    const sent = calls.length;
    await page.getByRole('switch', { name: 'CPU and memory load' }).click();
    await page.waitForSelector('#setting-system-load[pending]');
    await applyLine(page, 'system-load').getByRole('button', { name: 'Cancel' }).click();
    await until(page, () => !document.querySelector('cd-setting-row[pending]'));
    assert.equal(await page.getByRole('switch', { name: 'CPU and memory load' }).isChecked(), true);
    assert.deepEqual(changes(calls.slice(sent)), []);

    // The website's address: Candela uses it once it starts again, and says so.
    await openTab(page, h.url, 'connections');
    const bind = page.locator('#setting-bind input').first();
    // It and the pairing code stay hidden until a click; their Copy works meanwhile.
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    const drawn = () => page.locator('.st-board').evaluate((el) => el.outerHTML);
    const over = page.locator('#setting-bind .kit-private-text');
    const code = page.locator('#setting-pairing [data-part=secret]');
    await code.waitFor();
    assert.equal(await bind.inputValue(), '127.0.0.1:7733');
    assert.equal(await over.count(), 1, 'the address is hidden');
    assert.doesNotMatch(await drawn(), /482913|192\.168\.1\.20/);
    await page.locator('#setting-pairing').getByRole('button', { name: 'Copy' }).click();
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), '482913');
    await code.click();
    assert.equal(await code.innerText(), '482913');
    await code.click();
    assert.doesNotMatch(await drawn(), /482913/);
    await bind.focus();
    assert.equal(await over.count(), 1, 'the focus alone doesn’t show it');
    await bind.click();
    await over.waitFor({ state: 'detached' });
    await bind.fill('0.0.0.0:7733');
    await bind.press('Enter');
    await page.waitForSelector('#setting-bind[pending]');
    assert.match(await applyLine(page, 'bind').innerText(), /After Candela starts again/);
    await applyLine(page, 'bind').getByRole('button', { name: 'Apply' }).click();
    await until(page, () => !document.querySelector('#setting-bind[pending]'));
    assert.equal(state.settings.bind, '0.0.0.0:7733');
    assert.match(String(await page.locator('#setting-bind').textContent()), /starts again/);

    // Home Assistant has its own Apply: it connects to the broker again.
    await page.locator('#setting-mqtt-broker input').first().fill('homeassistant.local');
    await page.waitForSelector('#setting-mqtt-broker[pending]');
    await applyLine(page, 'mqtt-broker').getByRole('button', { name: 'Apply' }).click();
    await until(page, () => !document.querySelector('cd-setting-row[pending]'));
    assert.deepEqual(changes(calls).at(-1), 'PUT /api/mqtt {"host":"homeassistant.local"}');
    assert.equal(state.mqtt.host, 'homeassistant.local');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('on another computer every setting shows, those of the PC Candela runs on disabled with the reason', async () => {
    const { api } = service({ here: false });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    let locked = 0;
    for (const c of CATEGORIES) {
      await openTab(page, h.url, c.id);
      const r = await page.evaluate(() => {
        const rows = [...document.querySelectorAll('cd-setting-row[locked]')];
        return {
          rows: rows.length,
          unsaid: rows.filter((row) => !row.outerHTML.includes('Only on the PC Candela runs on')).map((row) => row.id),
          // A locked row's controls can't be used.
          usable: rows.flatMap((row) => [...row.querySelectorAll(':is(input, button, select, textarea)')]
            .filter((el) => !el.closest('cd-help') && !(/** @type {HTMLInputElement} */ (el).disabled) && el.getAttribute('aria-disabled') !== 'true')
            .map((el) => `${row.id}: ${el.outerHTML.slice(0, 60)}`)),
        };
      });
      assert.deepEqual(r.unsaid, [], c.id);
      assert.deepEqual(r.usable, [], c.id);
      assert.match(await page.locator('.st-page > cd-note').first().innerText(), /You’re on another computer/, c.id);
      locked += r.rows;
    }
    assert.ok(locked > 30, `${locked} rows say they belong to the PC Candela runs on`);
    assert.deepEqual(changes(calls), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the search finds settings in every tab, and its links open the row and mark it', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await openTab(page, h.url, 'general', '#/settings');
    const search = page.getByRole('searchbox', { name: 'Search settings' });
    await search.fill('tray');
    await page.waitForSelector('.st-found .settings-results');
    const found = await page.locator('.settings-result').allInnerTexts();
    for (const name of ['Tray icon', 'Tooltip on the tray icon', 'Value as the tray icon']) assert.ok(found.includes(name), found.join(', '));
    assert.match(await page.locator('.st-search p[role="status"]').innerText(), /\d+ settings? found/);
    // The list opens over the board, which stays.
    assert.equal(await page.locator('.st-board').isVisible(), true);
    // Enter opens the first one: the row in view, marked and focused, the list gone.
    await search.press('Enter');
    await until(page, () => location.hash === '#/settings/general/tray-icon');
    await page.waitForSelector('#setting-tray-icon[highlight]');
    assert.equal(await page.evaluate(() => document.activeElement?.id), 'setting-tray-icon');
    assert.equal(await page.locator('.st-found').count(), 0);

    // A row of another tab, clicked.
    await search.fill('nvidia');
    await page.locator('.settings-result', { hasText: 'NVIDIA graphics' }).click();
    await until(page, () => location.hash === '#/settings/pc/nvml');
    await page.waitForSelector('#setting-nvml[highlight]');
    assert.equal(await page.evaluate(() => document.activeElement?.id), 'setting-nvml');
    // The row on show already is marked again.
    await until(page, () => !document.querySelector('#setting-nvml[highlight]'));
    await search.fill('nvidia');
    await page.locator('.settings-result', { hasText: 'NVIDIA graphics' }).click();
    await page.waitForSelector('#setting-nvml[highlight]');
    // Nothing found says so; Escape closes the list.
    await search.fill('zzzz');
    await page.waitForSelector('.settings-none');
    await search.press('Escape');
    await until(page, () => !document.querySelector('.st-found'));
    // What moved to other pages is found under their names, at its place there.
    await search.fill('experimental');
    assert.equal(await page.locator('.settings-result', { hasText: 'Experimental drivers' }).getAttribute('href'), '#/modules/experimental');
    await search.fill('export a profile');
    assert.equal(await page.locator('.settings-result', { hasText: 'Export a profile' }).getAttribute('href'), '#/profiles');
    await search.fill('graphics cards');
    assert.equal(await page.locator('.settings-result', { hasText: /^Graphics cards$/ }).getAttribute('href'), '#/monitor/cards');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the search with the keyboard: ↓ and ↑ move through the settings found, ↑ from the first goes back to the field, Enter opens one', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    await openTab(page, h.url, 'general', '#/settings');
    const search = page.getByRole('searchbox', { name: 'Search settings' });
    await search.fill('pairing');
    await page.waitForSelector('.settings-results');
    const titles = await page.locator('.settings-result').allInnerTexts();
    assert.ok(titles.includes('Pairing code') && titles.length > 1, titles.join(', '));
    const focused = () => page.evaluate(() => document.activeElement?.closest('.settings-result, cd-input')?.textContent?.trim() ?? document.activeElement?.tagName);
    await search.press('ArrowDown');
    assert.equal(await focused(), titles[0]);
    await page.keyboard.press('ArrowDown');
    assert.equal(await focused(), titles[1]);
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('ArrowUp');
    assert.equal(await page.evaluate(() => document.activeElement?.closest('cd-input')?.getAttribute('label')), 'Search settings');
    await page.locator('.settings-result', { hasText: 'Pairing code' }).focus();
    await page.keyboard.press('Enter');
    await until(page, () => location.hash === '#/settings/connections/pairing');
    await page.waitForSelector('#setting-pairing[highlight]');
    assert.equal(await page.evaluate(() => document.activeElement?.id), 'setting-pairing');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('every setting the search knows has its row in its tab, or in the sheet its address opens, under the same name', async () => {
    const { api, state } = service({ settings: { optional_modules: ['wireview', 'war_thunder'] } });
    state.pairing.tailscale.installed = true;
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api });
    // Rows that show only in some cases, and why.
    const sometimes = new Set([
      'more-sources', // only without the WireView module
      'update-rates', // only a service that has it
      'setup-review', // only with a file read
    ]);
    /** @type {string[]} */
    const missing = [];
    for (const c of CATEGORIES) {
      await openTab(page, h.url, c.id);
      for (const s of SETTINGS.filter((x) => x.category === c.id && settingOn(x, 'windows') && !sometimes.has(x.id))) {
        await page.evaluate((x) => { location.hash = x; }, s.link);
        await page.waitForSelector(`#setting-${s.id}, cd-sheet.st-sheet dialog:popover-open`, { timeout: 3000 }).catch(() => missing.push(`${c.id}/${s.id}`));
        const heading = await page.evaluate((id) => document.querySelector(`cd-setting-row#setting-${id}`)?.getAttribute('heading') ?? '', s.id);
        if (heading && heading !== s.title) missing.push(`${c.id}/${s.id}: “${heading}”, the search says “${s.title}”`);
      }
    }
    assert.deepEqual(missing, []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Linux’ own sensor source has a row and is found on Linux, and not on Windows', async () => {
    for (const platform of ['linux', 'windows']) {
      const { api } = service({ platform });
      const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
      await openTab(page, h.url, 'pc');
      await page.waitForSelector('#setting-pdh, #setting-lhm, #setting-nvml');
      const rows = await page.evaluate(() => document.querySelectorAll('#setting-hwmon').length);
      assert.equal(rows, platform === 'linux' ? 1 : 0, platform);
      assert.deepEqual(problems, []);
      await context.close();
    }
  });

  test('on Linux the notifications row says whether the desktop shows them', async () => {
    for (const [desktop, help] of [[true, 'For every alert set to notify.'], [false, 'No notification service here']]) {
      const { api } = service({ platform: 'linux' });
      api['/api/status'] = { ...api['/api/status'], desktop_notifications: desktop };
      const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
      await openTab(page, h.url, 'general');
      const row = await page.waitForSelector('cd-setting-row#setting-notifications');
      assert.equal(await row.getAttribute('heading'), 'Desktop notifications');
      assert.ok(String(await row.evaluate((r) => /** @type {any} */ (r).help)).startsWith(help), String(desktop));
      assert.deepEqual(problems, []);
      await context.close();
    }
  });

  test('on Linux there is no Tray card, and the search finds none of its rows', async () => {
    const { api } = service({ platform: 'linux' });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await openTab(page, h.url, 'general');
    await page.waitForSelector('cd-setting-row#setting-language');
    await page.waitForSelector('cd-setting-row#setting-autostart');
    assert.equal(await page.locator('#setting-tray-icon, #setting-tray-temps').count(), 0);
    await page.getByRole('searchbox', { name: 'Search settings' }).fill('tray');
    await until(page, () => !!document.querySelector('.st-found'));
    const found = await page.locator('.settings-result').allInnerTexts();
    assert.ok(!found.some((f) => /tray/i.test(f)), found.join(', '));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('This PC on Linux leaves out the sources of Windows, and the idle rules where the system doesn’t tell Candela', async () => {
    const { api, state } = service({ platform: 'linux' });
    state.idle.supported = false;
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await openTab(page, h.url, 'pc');
    await page.waitForSelector('cd-setting-row#setting-hwmon');
    await page.waitForSelector('cd-setting-row#setting-fps');
    for (const id of ['gpu-counters', 'pawnio-cpu', 'hwinfo', 'superio', 'idle', 'idle-locked', 'idle-screens']) {
      assert.equal(await page.locator(`#setting-${id}`).count(), 0, id);
    }
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('every address a setting had before the five tabs leads to its place now, and marks it', async () => {
    // On Linux, which has every row of theirs.
    const { api } = service({ settings: { optional_modules: ['wireview'] }, platform: 'linux' });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await openTab(page, h.url, 'general');
    await otherPages(page);
    const go = (/** @type {string} */ from) => page.evaluate((x) => { location.hash = x; }, from);
    for (const [category, rows] of Object.entries(BEFORE)) {
      // Not the rows of Windows only (the tray's: the search's test opens one there).
      for (const id of rows.split(' ').filter((r) => settingOn(SETTINGS.find((e) => e.id === r) ?? /** @type {any} */ ({}), 'linux'))) {
        const to = nowAt(id);
        await go(`#/settings/${category}/${id}`);
        await until(page, (x) => location.hash === x, to).catch(() => assert.fail(`#/settings/${category}/${id} leads to ${to}`));
        if (!to.startsWith('#/settings/')) continue;
        const [, , tab, row] = to.split('/');
        await tabShown(page, tab);
        // Marked in the tab; or its sheet is open, with it in it or for it.
        await until(page, (x) => !!document.querySelector(`#setting-${x}[highlight]`) || !!document.querySelector('cd-sheet.st-sheet dialog:popover-open'), row)
          .catch(() => assert.fail(`${row} is marked`));
      }
    }
    // A row's own id, whatever its category.
    for (const id of ['fps', 'bind', 'token', 'mqtt-broker', 'quit']) {
      await go(`#/settings/${id}`);
      await until(page, (x) => location.hash === x, nowAt(id)).catch(() => assert.fail(`#/settings/${id}`));
    }
    // The categories there were, the ones before them, and one there never was.
    for (const [from, to] of [
      ['system', 'general/autostart'], ['devices', 'pc/hid'], ['lighting', 'pc/profile-fade'], ['quick', 'connections/stream-deck'],
      ['home-assistant', 'connections/mqtt'], ['developer', 'expert'], ['updates', 'updates'], ['service', 'connections/bind'],
      ['screen', 'pc/capture'], ['ambience', 'pc/capture'], ['ambience/screens', 'pc/screens'], ['games', 'expert/adapters'],
      ['games/adapters', 'expert/adapters'], ['about', 'about'], ['about/quit', 'general/quit'], ['diagnostics', 'expert/diagnostics'],
      ['startup', 'general/autostart'], ['dependencies', 'pc/dependencies'], ['programs', 'pc/programs'], ['nope', 'general'],
    ]) {
      await go(`#/settings/${from}`);
      await until(page, (x) => location.hash === `#/settings/${x}`, to).catch(() => assert.fail(`#/settings/${from} leads to ${to}`));
    }
    // Sensors has rows whose tab is another one: its own address goes where they are.
    await go('#/settings/sensors');
    await until(page, () => location.hash.startsWith('#/settings/pc'));
    for (const [from, to] of [['#/settings/devices/experimental', '#/modules/experimental'], ['#/settings/sensors/gpu-card-1', '#/monitor/cards/gpu-card-1'],
      ['#/settings/library', '#/modules'], ['#/settings/chroma', '#/games'], ['#/settings/sound-sources', '#/audio/lighting/sound-sources']]) {
      await go(from);
      await until(page, (x) => location.hash === x, to).catch(() => assert.fail(`${from} leads to ${to}`));
    }
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a sheet has an address: a click opens it, Escape and Back close it, and the focus goes back to what opened it', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await openTab(page, h.url, 'expert');
    const dialog = page.locator('cd-sheet.st-sheet dialog:popover-open');
    const link = page.locator('#setting-diagnostics .st-open');
    await link.click();
    await dialog.waitFor();
    assert.equal(await page.evaluate(() => location.hash), '#/settings/expert/diagnostics');
    assert.equal(await dialog.getByRole('heading').first().innerText(), 'Diagnostics');
    assert.equal(await link.isVisible(), true, 'the row stays in the page');
    await page.keyboard.press('Escape');
    await dialog.waitFor({ state: 'detached' });
    await until(page, () => location.hash === '#/settings/expert');
    assert.equal(await page.evaluate(() => !!document.activeElement?.closest('#setting-diagnostics')), true, 'the focus on the row');
    // Back closes it, Forward opens it again.
    await link.click();
    await dialog.waitFor();
    await page.goBack();
    await dialog.waitFor({ state: 'detached' });
    await page.goForward();
    await dialog.waitFor();
    await page.goBack();
    await dialog.waitFor({ state: 'detached' });
    // Opened by its address: closing goes to the tab, not out of the website.
    await openTab(page, h.url, 'connections', '#/settings/connections/pairing-link');
    await dialog.waitFor();
    // Opened to be used: the QR code, the code and the link show at once.
    assert.equal(await dialog.locator('cd-qr svg[role="img"]').count(), 1);
    assert.match(await dialog.innerText(), /482913[^]*http:\/\/192\.168\.1\.20:7733\/\?pair=482913/);
    await page.keyboard.press('Escape');
    await until(page, () => location.hash === '#/settings/connections');
    assert.equal(await page.evaluate(() => !!document.activeElement?.closest('#setting-pairing-link, #setting-pairing')), true, 'the focus on its row');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a sheet stays closed when the page draws itself just as it closes', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await openTab(page, h.url, 'expert');
    // As when a reading arrives in that moment: after Escape or the click, before the browser says it closed.
    await page.evaluate(() => {
      const draw = () => /** @type {any} */ (document.querySelector('cd-settings')).requestUpdate();
      for (const type of ['keydown', 'click']) window.addEventListener(type, draw);
    });
    const dialog = page.locator('cd-sheet.st-sheet dialog:popover-open');
    const closes = [() => page.keyboard.press('Escape'), () => dialog.getByRole('button', { name: 'Close' }).click()];
    for (const close of closes) {
      await page.locator('#setting-diagnostics .st-open').click();
      await dialog.waitFor();
      await close();
      await until(page, () => location.hash === '#/settings/expert');
      await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
      assert.equal(await dialog.count(), 0);
    }
    assert.deepEqual(problems, []);
    await context.close();
  });

  /** Opens Connections with Tailscale as `tailscale` says. @param {{ bind?: string, on?: boolean, tailscale?: Record<string, any> }} o */
  async function connections({ bind = '127.0.0.1:7733', on = false, tailscale = {} } = {}) {
    const s = service({ settings: { tailscale: on } });
    Object.assign(s.state.pairing, { bind });
    Object.assign(s.state.pairing.tailscale, tailscale);
    const p = await h.page({ width: 1440, height: 900, api: s.api });
    await openTab(p.page, h.url, 'connections');
    await until(p.page, () => !/Loading/.test(document.querySelector('#setting-pairing')?.textContent ?? 'Loading'));
    return { ...p, ...s, row: p.page.locator('#setting-tailscale') };
  }

  test('Tailscale has its row only where it is installed; its switch works at once and shows the address, hidden', async () => {
    const none = await connections();
    assert.equal(await none.row.count(), 0);
    await none.context.close();

    const { page, row, state, calls, problems, context } = await connections({ tailscale: { installed: true, connected: true } });
    const toggle = page.getByRole('switch', { name: 'Tailscale' });
    assert.equal(await toggle.isChecked(), false);
    assert.doesNotMatch(await row.innerText(), /connected/i);
    assert.match(await page.locator('#setting-pairing').innerText(), /Only this PC can reach Candela/);
    await toggle.click();
    const address = row.locator('cd-secret [data-part=secret]');
    await address.waitFor();
    assert.deepEqual(changes(calls), ['PATCH /api/settings {"tailscale":true}'], 'no Apply, no restart');
    assert.doesNotMatch(await page.locator('.st-board').evaluate((el) => el.outerHTML), /100\.101\.102\.103/);
    await address.click();
    assert.equal(await address.innerText(), '100.101.102.103');
    await page.locator('#setting-pairing [data-part=secret]').waitFor();
    // Undo, and the row and the code follow.
    await undo(page);
    await until(page, () => /Only this PC/.test(document.querySelector('#setting-pairing')?.textContent ?? ''));
    assert.equal(await address.count(), 0);
    assert.equal(state.settings.tailscale, false);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the Tailscale row says when it isn’t connected, why it can’t listen, and when the website’s address covers it', async () => {
    for (const [o, says] of /** @type {[Parameters<typeof connections>[0], RegExp][]} */ ([
      [{ on: true, tailscale: { installed: true } }, /Not connected/],
      [{ on: false, tailscale: { installed: true } }, /Not connected/],
      [{ on: true, tailscale: { installed: true, connected: true, error: 'another program already uses port 7733 on this PC\'s Tailscale address' } }, /Another program already uses port 7733/],
      [{ on: true, bind: '0.0.0.0:7733', tailscale: { installed: true, connected: true } }, /Through the website address/],
    ])) {
      const { page, row, problems, context } = await connections(o);
      assert.match(await row.innerText(), says);
      assert.equal(await page.getByRole('switch', { name: 'Tailscale' }).isChecked(), !!o?.on);
      assert.ok(Number((await row.boundingBox())?.height) <= 40.5);
      assert.deepEqual(problems, []);
      await context.close();
    }
  });

  test('the pairing sheet: Tailscale first, the local network beside it, and the way to the switch while it is off', async () => {
    const sheet = async (/** @type {Parameters<typeof connections>[0]} */ o) => {
      const p = await connections(o);
      await p.page.evaluate(() => { location.hash = '#/settings/connections/pairing-link'; });
      const dialog = p.page.locator('cd-sheet.st-sheet dialog');
      await dialog.waitFor();
      return { ...p, dialog };
    };
    const connected = { installed: true, connected: true };
    // Both ways.
    const both = await sheet({ on: true, bind: '192.168.1.20:7733', tailscale: connected });
    assert.equal(await both.dialog.getByRole('radio', { name: 'Tailscale' }).isChecked(), true);
    assert.match(await both.dialog.innerText(), /http:\/\/100\.101\.102\.103:7733\/\?pair=482913/);
    const drawn = () => both.dialog.locator('cd-qr svg').evaluate((el) => el.innerHTML);
    const first = await drawn();
    await both.dialog.locator('.seg label', { hasText: 'Local network' }).click();
    await until(both.page, () => /http:\/\/192\.168\.1\.20:7733/.test(document.querySelector('cd-sheet.st-sheet dialog')?.textContent ?? ''));
    assert.doesNotMatch(await both.dialog.innerText(), /100\.101/);
    assert.notEqual(await drawn(), first, 'the QR code follows');
    assert.deepEqual(both.problems, []);
    await both.context.close();
    // Tailscale alone: no choice.
    const alone = await sheet({ on: true, tailscale: connected });
    assert.equal(await alone.dialog.getByRole('radio').count(), 0);
    assert.match(await alone.dialog.innerText(), /http:\/\/100\.101\.102\.103:7733/);
    await alone.context.close();
    // The local network alone, Tailscale off: as without it.
    const lan = await sheet({ bind: '192.168.1.20:7733', tailscale: connected });
    assert.equal(await lan.dialog.getByRole('radio').count(), 0);
    assert.match(await lan.dialog.innerText(), /http:\/\/192\.168\.1\.20:7733/);
    await lan.context.close();
    // Neither: the way to the switch, or why there is nothing to scan.
    const off = await sheet({ tailscale: connected });
    assert.equal(await off.dialog.locator('cd-qr').count(), 0);
    await off.dialog.getByRole('link', { name: 'Turn on Tailscale' }).click();
    await off.page.waitForSelector('#setting-tailscale[highlight]');
    await off.context.close();
    const idle = await sheet({ on: true, tailscale: { installed: true } });
    assert.match(await idle.dialog.innerText(), /Tailscale isn’t connected on this PC/);
    await idle.context.close();
    const without = await sheet({});
    assert.doesNotMatch(await without.dialog.innerText(), /Tailscale/);
    await without.context.close();
  });

  test('a tab asks the service only for what it shows, and a visit asks nothing on GitHub or Open VSX', async () => {
    const { api } = service();
    const { page, problems, context, calls } = await h.page({ width: 1440, height: 900, api });
    /** @type {string[]} */
    const outside = [];
    page.on('request', (r) => { if (new URL(r.url()).origin !== new URL(h.url).origin && /^https?:/.test(r.url())) outside.push(r.url()); });
    /** What opening a tab asked for. @type {Record<string, Set<string>>} */
    const by = {};
    for (const c of CATEGORIES) {
      await openTab(page, h.url, c.id);
      await page.waitForTimeout(400);
      by[c.id] = asked(calls.splice(0));
    }
    const only = (/** @type {string} */ path, /** @type {string[]} */ tabs) => assert.deepEqual(Object.keys(by).filter((x) => by[x].has(path)), tabs, `${path} is asked for by`);
    only('/api/mqtt', ['connections']);
    only('/api/hotkeys', ['connections']);
    only('/api/idle', ['pc']);
    only('/api/makers', ['updates']);
    only('/api/firmware', ['updates']);
    only('/api/setup/backups', ['general']);
    // The release notes come from GitHub, the theme search from Open VSX, both
    // through the service: neither is asked by opening a tab.
    for (const [id, paths] of Object.entries(by)) {
      for (const p of paths) assert.doesNotMatch(p, /notes|releases|vsx|marketplace|themes\/search|import\/search/, `${id} asks ${p}`);
    }
    assert.deepEqual(outside, []);
    // Another tab chosen: the one left asks nothing more.
    await page.locator('.st-head cd-tabs a[href="#/settings/expert"]').click();
    await tabShown(page, 'expert');
    await page.locator('.st-head cd-tabs a[href="#/settings/appearance"]').click();
    await tabShown(page, 'appearance');
    await page.waitForTimeout(300);
    calls.splice(0);
    await page.waitForTimeout(2500);
    assert.deepEqual([...asked(calls)].filter((p) => !['/api/status', '/api/appearance', '/api/themes'].includes(p)), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('from 390 to 3840 px: the tabs stay put from one to the next, one column to 1100 px, nothing sticking out of its card', async () => {
    for (const width of [390, 900, 1100, 1280, 1920, 2560, 3840]) {
      const { api } = service();
      const { page, problems, context } = await h.page({ width, height: 900, api });
      /** @type {Record<string, number> | null} */
      let first = null;
      for (const c of CATEGORIES) {
        await openTab(page, h.url, c.id);
        await page.evaluate(() => window.scrollTo(0, 0));
        const r = await page.evaluate(() => {
          const box = (/** @type {Element | null} */ el) => el?.getBoundingClientRect() ?? { left: -1, top: -1, width: -1, right: -1 };
          const tabs = box(document.querySelector('.st-head cd-tabs'));
          const find = box(document.querySelector('cd-input.settings-search'));
          const head = box(document.querySelector('cd-page-header [data-part="page-title"]'));
          const body = box(document.querySelector('.st-page'));
          return {
            stay: [tabs.left, tabs.top, find.left, find.top, head.left, head.top, body.left, body.top].map(Math.round),
            columns: new Set([...document.querySelectorAll('.st-page cd-grid > cd-card')].map((x) => Math.round(x.getBoundingClientRect().left))).size,
            over: document.documentElement.scrollWidth - window.innerWidth,
            // Controls wider than the card they're in (a field's box, a list, buttons).
            out: [...document.querySelectorAll('.st-page cd-card :is(.kit-box, input, select, textarea, button, a, cd-segmented, cd-switch)')].filter((el) => {
              const b = el.getBoundingClientRect();
              const card = /** @type {Element} */ (el.closest('cd-card')).getBoundingClientRect();
              // Visually hidden ones (a file's input) are 1 px.
              return b.width > 1 && b.height > 1 && (b.left < card.left - 0.5 || b.right > card.right + 0.5);
            }).map((el) => `${el.localName} in ${el.closest('[id^="setting-"]')?.id}`),
            wide: [...document.querySelectorAll('.st-page cd-card')].filter((el) => el.getBoundingClientRect().right > body.right + 0.5).length,
          };
        });
        assert.ok(r.over <= 0, `${width} px, ${c.id}: ${r.over} px too wide`);
        assert.deepEqual(r.out, [], `${width} px, ${c.id}: controls past their card`);
        assert.equal(r.wide, 0, `${width} px, ${c.id}: cards past the page`);
        if (width <= 1100) assert.equal(r.columns, 1, `${width} px, ${c.id}: one column`);
        if (!first) first = /** @type {any} */ (r.stay);
        else assert.deepEqual(r.stay, first, `${width} px, ${c.id}: the head moved`);
      }
      assert.deepEqual(problems, [], `${width} px`);
      await context.close();
    }
  });

  test('on a phone: the tabs, a tab’s cards in one column, a sheet over the whole window; 44 px targets', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 390, height: 780, api, touch: true });
    for (const c of CATEGORIES) {
      await openTab(page, h.url, c.id);
      const r = await page.evaluate(() => ({
        over: document.documentElement.scrollWidth - window.innerWidth,
        // A switch's target is its line (the label around it), a button its own box.
        small: [...document.querySelectorAll('.st-page :is(cd-switch .switch-row, cd-button > :is(button, a), .st-open), .st-head cd-tabs a')]
          .map((el) => ({ el, b: el.getBoundingClientRect() }))
          .filter(({ b }) => b.height > 0 && b.height < 44)
          .map(({ el, b }) => `${el.closest('[id^="setting-"]')?.id ?? el.textContent?.trim()}: ${Math.round(b.width)} × ${Math.round(b.height)}`),
      }));
      assert.ok(r.over <= 0, c.id);
      assert.deepEqual(r.small, [], `${c.id}: every button, switch and tab is a 44 px target`);
    }
    await openTab(page, h.url, 'general', '#/settings/general/setup-backups');
    const sheet = page.locator('cd-sheet.st-sheet dialog:popover-open');
    await sheet.waitFor();
    await until(page, () => Math.round(document.querySelector('cd-sheet.st-sheet dialog:popover-open')?.getBoundingClientRect().width ?? 0) === 390);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a new version: a dot on Updates’ tab and one line on Version with its button, which installs it as before; no second notice', async () => {
    const { api } = service();
    api['POST /api/update/install'] = () => ({ ok: true });
    const { page, problems, context, calls } = await h.page({ width: 1440, height: 900, api });
    const update = { ...(/** @type {any} */ (api['/api/update'])), package: 'windows', available: { version: '0.1.20', notes: '## New' }, checked_at: Date.now() / 1000 - 3600, needs_admin: false };
    api['/api/update'] = () => update;
    // What the shell does with that answer (js/shell.js).
    const tell = () => page.evaluate(async () => { (await import('/js/shell/state.js')).updateReady.value = '0.1.20'; });
    await openTab(page, h.url, 'pc');
    await tell();
    await page.waitForSelector('.st-news');
    assert.equal(await page.locator('.st-news').count(), 1);
    await page.locator('.st-head cd-tabs a', { hasText: 'Updates' }).click();
    await tabShown(page, 'updates');
    await until(page, () => /0\.1\.20 ready/.test(document.querySelector('#setting-update-now')?.textContent ?? ''));
    assert.equal((await page.locator('body').innerText()).match(/0\.1\.20/g)?.length, 1, 'said once');
    await page.locator('#setting-update-now').getByRole('button', { name: /^Install 0\.1\.20/ }).click();
    assert.deepEqual(changes(calls), ['POST /api/update/install null']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Updates: Later, Skip and Undo are kept by the service, and the dot goes with them', async () => {
    const { api } = service();
    /** @type {any} */
    const update = { ...(/** @type {any} */ (api['/api/update'])), package: 'windows', available: { version: '0.1.20', notes: '## New' }, checked_at: Date.now() / 1000 - 3600, needs_admin: false, choice: null, went_back_from: null };
    api['/api/update'] = () => update;
    api['POST /api/update/choice'] = (/** @type {{ body: any }} */ { body }) => {
      update.choice = body.choice === 'later' ? { kind: 'later', until: 1_798_761_600 } : body.choice === 'skip' ? { kind: 'skip' } : null;
      return update;
    };
    const { page, problems, context, calls } = await h.page({ width: 1440, height: 900, api });
    await openTab(page, h.url, 'updates');
    const line = page.locator('#setting-update-now');
    const says = (/** @type {string} */ text) => until(page, (x) => document.querySelector('#setting-update-now')?.textContent?.includes(x), text);
    /** @param {string} name */
    const pick = async (name) => {
      await line.getByRole('button', { name: 'More for 0.1.20' }).click();
      await page.getByRole('menuitem', { name, exact: true }).click();
    };
    await says('0.1.20 ready');
    await pick('Later');
    await says('Until ');
    await undo(page);
    await says('0.1.20 ready');
    await pick('Skip this version');
    await says('Skipped');
    // Still installable by hand, and offered again on request.
    assert.equal(await line.getByRole('button', { name: 'Install 0.1.20' }).isEnabled(), true);
    await pick('Offer it again');
    await says('0.1.20 ready');
    assert.deepEqual(changes(calls), ['later', 'offer', 'skip', 'offer'].map((choice) => `POST /api/update/choice ${JSON.stringify({ version: '0.1.20', choice })}`));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Updates: a check that failed says so with the whole reason, never “Up to date”, and no token is asked for', async () => {
    const { api } = service();
    const why = 'GitHub allows only 60 requests an hour from one internet connection, and they are used up (403): it works again in 12 minutes';
    api['/api/update'] = { .../** @type {any} */ (api['/api/update']), package: 'windows', available: null, checked_at: Date.now() / 1000 - 60, error: why, needs_admin: false, choice: null, went_back_from: null };
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await openTab(page, h.url, 'updates');
    const line = page.locator('#setting-update-now');
    await until(page, () => /Checked/.test(document.querySelector('#setting-update-now')?.textContent ?? ''));
    const said = await line.innerText();
    assert.doesNotMatch(said, /Up to date/);
    assert.match(said, /GitHub allows only 60 requests an hour .* it works again in 12 minutes/);
    const note = line.locator('cd-note p');
    assert.equal(await note.evaluate((e) => e.scrollWidth > e.clientWidth), false, 'not cut off');
    // The releases are public: nothing asks for a GitHub token.
    assert.equal(await page.locator('#setting-token').count(), 0);
    assert.equal(await page.locator('#setting-repo').count(), 1, 'where they come from is still shown');
    assert.doesNotMatch(await page.locator('main').innerText(), /token/i);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Updates: an older version that didn’t work with its settings names the backup that holds the ones from before', async () => {
    const { api } = service();
    api['/api/update'] = { .../** @type {any} */ (api['/api/update']), package: 'windows', available: null, checked_at: Date.now() / 1000 - 60, needs_admin: false, choice: null, went_back_from: null,
      rolled_back: { version: '0.1.18', reason: 'Candela 0.1.18 started 2 times without answering', settings_backup: 'candela-2026-12-29-1200-before-restore.zip' } };
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await openTab(page, h.url, 'updates');
    const note = page.locator('#setting-update-now cd-note');
    await note.waitFor();
    assert.match(await note.innerText(), /Candela 0\.1\.18 didn’t work, so this version came back\..*Your settings from before going back are in the backup candela-2026-12-29-1200-before-restore\.zip\./s);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Other versions: the list in a side sheet; a newer one installs at once, going back asks first, says what is wrong with it and offers its settings', async () => {
    const { api } = service();
    /** @type {any} */
    const update = { ...(/** @type {any} */ (api['/api/update'])), package: 'windows', available: null, checked_at: Date.now() / 1000 - 3600, needs_admin: false, choice: null, went_back_from: null };
    api['/api/update'] = () => update;
    api['/api/update/versions'] = { current: '0.2.0', versions: [
      { version: '0.2.1-beta.1', prerelease: true, older: false, published_at: '2026-12-26T10:00:00Z', problems: [], settings_from: null },
      { version: '0.2.0', prerelease: false, older: false, published_at: '2026-12-20T10:00:00Z', problems: [], settings_from: null },
      { version: '0.2.0-beta.3', prerelease: true, older: true, published_at: '2026-12-10T10:00:00Z', problems: ['gpu_tuning', 'one_this_page_does_not_know'], settings_from: 1_797_771_781 },
      { version: '0.1.18', prerelease: false, older: true, published_at: '2026-11-10T10:00:00Z', problems: [], settings_from: null },
    ] };
    api['POST /api/update/install'] = () => update;
    const { page, problems, context, calls } = await h.page({ width: 1440, height: 900, api });
    await openTab(page, h.url, 'updates', '#/settings/updates/versions');
    const sheet = page.locator('cd-sheet.st-sheet dialog:popover-open');
    const item = (/** @type {string} */ v) => sheet.locator(`cd-item[data-version="${v}"]`);
    await item('0.1.18').waitFor();
    assert.equal(await sheet.locator('cd-item').count(), 4);
    assert.match(await item('0.2.0').innerText(), /Running/);
    assert.equal(await item('0.2.0').getByRole('button', { name: /^(Install|Go back)/ }).count(), 0);
    assert.match(await item('0.2.0-beta.3').innerText(), /2 known faults/);

    // Going back: asked first; without the tick, today's settings stay.
    const dialog = page.locator('cd-dialog dialog[open]');
    await item('0.1.18').getByRole('button', { name: 'Go back to 0.1.18' }).click();
    await dialog.waitFor();
    assert.equal(await dialog.locator('cd-checkbox').count(), 0, 'no backup made with it: nothing to offer');
    assert.match(await dialog.locator('[data-role="hotkeys"]').innerText(), /Hotkeys have to be set again in that version/, 'as old as 0.2.0-beta.2 or older');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await dialog.waitFor({ state: 'detached' }).catch(() => {});
    assert.deepEqual(changes(calls), []);
    await item('0.2.0-beta.3').getByRole('button', { name: 'Go back to 0.2.0-beta.3' }).click();
    await dialog.waitFor();
    assert.match(await dialog.innerText(), /can freeze the PC[\s\S]*one_this_page_does_not_know/, 'a fault without words here by its name');
    assert.equal(await dialog.locator('[data-role="hotkeys"]').count(), 0, 'newer than 0.2.0-beta.2');
    assert.deepEqual(await page.evaluate(async () => {
      const { atMost } = await import('/js/pages/settings/update-versions.js');
      return [['0.2.0-beta.2', true], ['v0.2.0-beta.1', true], ['0.1.18', true], ['0.2.0-beta.10', false], ['0.2.0', false], ['0.2.0-rc.1', false], ['nonsense', false]]
        .filter(([v, want]) => atMost(String(v), '0.2.0-beta.2') !== want).map(([v]) => v);
    }), [], 'versions compared as versions');
    await dialog.getByRole('checkbox', { name: /With the settings from/ }).check();
    await dialog.getByRole('button', { name: 'Go back', exact: true }).click();
    await until(page, () => !document.querySelector('cd-dialog dialog[open]'));
    await item('0.2.1-beta.1').getByRole('button', { name: 'Install 0.2.1-beta.1' }).click();
    await page.waitForTimeout(200);
    assert.deepEqual(changes(calls), [
      `POST /api/update/install ${JSON.stringify({ version: '0.2.0-beta.3', settings: true })}`,
      `POST /api/update/install ${JSON.stringify({ version: '0.2.1-beta.1' })}`,
    ]);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the sheets Components and Other lighting programs: Install and Stop ask first, then the button is busy until the service answers, and the install shows its steps', async () => {
    const { api } = service();
    const system = /** @type {any} */ (/** @type {() => unknown} */ (api['/api/system'])());
    system.programs = system.programs.map((/** @type {any} */ p) => (p.app === 'SignalRGB' ? { ...p, running: true, processes: ['SignalRgb.exe'] } : p));
    /** PawnIO's install, once asked for: under way at the download. @type {any} */
    let job = null;
    /** The service's answers, held until the test lets them go. @type {(() => void)[]} */
    const held = [];
    const hold = (/** @type {unknown} */ value) => new Promise((ok) => held.push(() => ok(value)));
    // The button is busy a moment before the request arrives here.
    const letGo = async () => {
      for (let i = 0; !held.length && i < 200; i++) await new Promise((ok) => setTimeout(ok, 20));
      assert.ok(held.length, 'the request came');
      held.shift()?.();
    };
    api['/api/system'] = () => ({ ...system, dependencies: system.dependencies.map((/** @type {any} */ d) => (d.id === 'pawnio' ? { ...d, job } : d)) });
    api['POST /api/system/install'] = () => {
      job = { state: 'running', step: 'downloading', method: 'direct', progress: 0.4, message: 'Downloading PawnIO 2.0.0…' };
      return hold({ ok: true, job });
    };
    api['POST /api/conflicts/stop'] = () => hold({ stopped: ['SignalRgb.exe'], failed: [] });
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api });
    await openTab(page, h.url, 'pc', '#/settings/pc/dependencies');
    // The question over the sheet.
    const dialog = page.locator('cd-dialog dialog[open]');

    // Install: the dialog says how; Cancel does nothing.
    const install = page.locator('#setting-dep-pawnio').getByRole('button', { name: 'Install' });
    await install.click();
    assert.match(await dialog.innerText(), /maker’s own installer for PawnIO \(version 2\.0\.0\) from pawnio\.eu/);
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await dialog.waitFor({ state: 'hidden' });
    assert.deepEqual(changes(calls), []);
    await install.click();
    await dialog.getByRole('button', { name: 'Install' }).click();
    await until(page, () => document.querySelector('#setting-dep-pawnio cd-button[busy]')?.textContent?.includes('Starting'));
    await letGo();
    await until(page, () => !!document.querySelector('#setting-dep-pawnio cd-steps'));
    const row = page.locator('#setting-dep-pawnio');
    assert.equal(await row.locator('[aria-current="step"] .kit-step-label').innerText(), 'Download');
    assert.equal(await row.getByRole('progressbar').getAttribute('aria-valuenow'), '40');
    assert.match(await row.locator('.install-message').innerText(), /^Downloading PawnIO 2\.0\.0/);

    // Stop: the dialog names the program and what it ends.
    await openTab(page, h.url, 'pc', '#/settings/pc/programs');
    const stop = page.locator('#setting-program-signalrgb').getByRole('button', { name: 'Stop' });
    await stop.click();
    assert.match(await dialog.innerText(), /SignalRgb\.exe/);
    await dialog.getByRole('button', { name: 'Stop SignalRGB' }).click();
    await until(page, () => !!document.querySelector('#setting-program-signalrgb cd-button[busy]'));
    await letGo();
    await until(page, () => !document.querySelector('#setting-program-signalrgb cd-button[busy]'));
    assert.deepEqual(changes(calls), [
      'POST /api/system/install {"id":"pawnio"}',
      'POST /api/conflicts/stop {"app":"SignalRGB","processes":["SignalRgb.exe"]}',
    ]);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Other lighting programs: Start with Windows shows the entries before turning them off, and turns back on', async () => {
    const { api } = service();
    const system = /** @type {any} */ (/** @type {() => unknown} */ (api['/api/system'])());
    const entry = (/** @type {Record<string, unknown>} */ e) => ({ label: null, start: null, kept: null, shared: null, with: [], by_candela: false, needs_admin: true, ...e });
    let keepOff = false;
    const autostart = () => ({
      supported: true, known: true, on: !keepOff, keep_off: keepOff, services: 'manual', has_services: true, admin_needed: false, note: null,
      warning: 'iCUE’s services also run Corsair coolers’ fans and screens.',
      entries: [
        entry({ id: 'run_machine:Corsair iCUE5 Software', kind: 'run_machine', name: 'Corsair iCUE5 Software', command: '"C:\\Program Files\\Corsair\\Corsair iCUE5 Software\\iCUE Launcher.exe" --autorun', on: !keepOff, switchable: true, by_candela: keepOff }),
        entry({ id: 'service:CorsairService', kind: 'service', name: 'CorsairService', label: 'Corsair Service', command: 'C:\\Program Files\\Corsair\\Corsair iCUE5 Software\\clink\\Corsair.Service.exe', on: !keepOff, start: keepOff ? 'manual' : 'automatic', switchable: true, by_candela: keepOff }),
        entry({ id: 'service:CorsairDeviceControlService', kind: 'service', name: 'CorsairDeviceControlService', command: 'x.exe', on: true, start: 'automatic', switchable: false, kept: 'shared', shared: 'Corsair Device Control Service', with: ['iCUE', 'Gigabyte Control Center / RGB Fusion'] }),
      ],
    });
    api['/api/system'] = () => ({ ...system, admin: true, programs: system.programs.map((/** @type {any} */ p) => (p.app === 'iCUE' ? { ...p, autostart: autostart() } : p)) });
    api['POST /api/conflicts/autostart'] = (/** @type {{ body: Record<string, any> }} */ { body }) => {
      keepOff = !body.start_with_windows;
      return { app: 'iCUE', changed: ['Run value Corsair iCUE5 Software', 'service CorsairService'], failed: [], needs_admin: false, autostart: autostart() };
    };
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api });
    await openTab(page, h.url, 'pc', '#/settings/pc/programs');
    const row = page.locator('#setting-program-icue');
    await row.locator('cd-switch').waitFor();
    assert.match(await row.innerText(), /Starts with Windows/);
    assert.match(await row.innerText(), /Also used by iCUE and Gigabyte Control Center \/ RGB Fusion: left as it is/);
    const toggle = row.getByRole('switch', { name: 'Start with Windows' });
    // The question over the sheet.
    const dialog = page.locator('cd-dialog dialog[open]');

    // Off asks first, naming each entry it turns off; Cancel leaves it on.
    await toggle.click();
    const text = await dialog.innerText();
    assert.match(text, /Keep iCUE from starting with Windows\?/);
    assert.match(text, /Corsair iCUE5 Software/);
    assert.match(text, /Corsair Service/);
    assert.match(text, /set to Manual/);
    assert.match(text, /Left as they are: CorsairDeviceControlService/);
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await dialog.waitFor({ state: 'hidden' });
    await until(page, () => (/** @type {HTMLInputElement | null} */ (document.querySelector('#setting-program-icue cd-switch input')))?.checked === true);
    assert.deepEqual(changes(calls), []);

    // Turned off: the entries the user saw go to the service.
    await toggle.click();
    await dialog.getByRole('button', { name: 'Turn off' }).click();
    await until(page, () => document.querySelector('#setting-program-icue')?.textContent?.includes('Kept from starting with Windows'));
    assert.equal(await toggle.isChecked(), false);
    assert.match(await row.innerText(), /Turned off by Candela/);

    // On again: no question, everything goes back.
    await toggle.click();
    await until(page, () => document.querySelector('#setting-program-icue')?.textContent?.includes('Starts with Windows'));
    assert.deepEqual(changes(calls), [
      'POST /api/conflicts/autostart {"app":"iCUE","start_with_windows":false,"entries":["run_machine:Corsair iCUE5 Software","service:CorsairService"]}',
      'POST /api/conflicts/autostart {"app":"iCUE","start_with_windows":true}',
    ]);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the problem report shows section by section, and is saved and copied without what is unticked', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: h.url });
    await openTab(page, h.url, 'expert');
    await page.locator('#setting-problem-report .st-open').click();
    const sheet = page.locator('cd-sheet.st-sheet dialog:popover-open');
    const sections = sheet.locator('[data-report-section]');
    await until(page, () => document.querySelectorAll('[data-report-section] pre').length === 4);
    assert.deepEqual(await sections.locator('cd-checkbox').evaluateAll((all) => all.map((x) => /** @type {any} */ (x).label)), ['Versions', 'Settings', 'Log', 'From a newer service']);
    assert.equal(await sections.nth(1).locator('pre').innerText(), 'bind: [address 1]:7733\npairing_code: [set]', 'the text without its title, which the tick has');
    assert.deepEqual(await unnamedControls(page), []);

    await sections.nth(2).getByRole('checkbox').click();
    assert.equal(await sections.nth(2).locator('pre').count(), 0, 'what is left out doesn’t show');
    const wanted = 'Candela problem report, 2026-12-24 10:11 UTC\n\n== Versions ==\nCandela 0.1.19\n\n== Settings ==\nbind: [address 1]:7733\npairing_code: [set]\n\n== From a newer service ==\nx\n';
    const waiting = page.waitForEvent('download');
    await sheet.getByRole('button', { name: 'Save' }).click();
    const file = await waiting;
    assert.equal(file.suggestedFilename(), 'candela-report-0.1.19-2026-12-24.txt');
    assert.equal(await readFile(await file.path(), 'utf8'), wanted);
    await sheet.getByRole('button', { name: 'Copy' }).click();
    await until(page, () => !!document.querySelector('cd-toast'));
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), wanted);

    // Nothing ticked: nothing to save. Opened again, every section is back.
    for (const i of [0, 1, 3]) await sections.nth(i).getByRole('checkbox').click();
    assert.equal(await sheet.getByRole('button', { name: 'Save' }).isDisabled(), true);
    await page.keyboard.press('Escape');
    await sheet.waitFor({ state: 'detached' });
    await page.locator('#setting-problem-report .st-open').click();
    await until(page, () => document.querySelectorAll('[data-report-section] pre').length === 4);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Appearance’s module loads right after the page, without the tab opening', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
    await openTab(page, h.url, 'expert');
    await until(page, () => !!customElements.get('cd-appearance-settings'));
    assert.deepEqual(problems, []);
    await context.close();
  });
});
