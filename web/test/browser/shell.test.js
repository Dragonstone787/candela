// The shell (js/shell/, docs/develop/website-frame.md, "The frame") in a browser, the whole
// website against a pretend service and live connection: the side nav, the rail
// and its Now popover, the phone's bars and More sheet, the Now block and its
// quick lighting, Settings at the foot of the nav, the page
// header, search, the banners (the safety banner over a modal dialog), the old
// addresses, and the keyboard and names throughout.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, start, unnamedControls, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';
import { CATEGORIES } from '../../js/pages/settings/search-index.js';

const skip = await skipReason();

/** The pages in the side nav: Home, then each section, then the foot. */
const SECTIONS = [
  ['', ['Home']],
  ['Hardware', ['Devices', 'Lighting', 'Cooling', 'Audio', 'Keybinds']],
  ['System', ['Performance', 'Monitor', 'On-screen display']],
  ['Automation', ['Games', 'Profiles']],
];
const PAGES = SECTIONS.flatMap(([, p]) => p);
const FOOT = ['Modules', 'Settings'];

describe('the shell', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /**
   * The whole website at `hash`, `width` px wide, live, with `more` answers.
   * @param {string} hash @param {{ width?: number, height?: number, touch?: boolean, more?: Record<string, unknown> }} [o]
   */
  async function site(hash, { width = 1280, height = 900, touch = false, more = {} } = {}) {
    const p = await h.page({ width, height, touch, api: pretend(more) });
    const live = await liveService(p.page);
    await p.page.goto(`${h.url}/${hash}`);
    return { ...p, live };
  }
  /** The element with the focus, described. @param {import('playwright-core').Page} page */
  const focused = (page) => page.evaluate(() => {
    const a = document.activeElement;
    return a ? `${a.tagName.toLowerCase()}${a.getAttribute('data-part') ? `[${a.getAttribute('data-part')}]` : ''}: ${(a.getAttribute('aria-label') || a.textContent || '').trim().replace(/\s+/g, ' ')}` : '';
  });
  /** The page title in the header. @param {import('playwright-core').Page} page */
  const title = (page) => page.locator('cd-page-header [data-part="page-title"]').innerText();

  test('side nav: Home, the pages under their sections, then the Now row, Modules and Settings at the foot; the one on show marked; a link opens its page and its title takes the focus', async () => {
    const { page, problems, context } = await site('#/devices');
    await shows(page, 'devices');
    assert.equal(await page.getAttribute('cd-app', 'data-layout'), 'side');
    assert.equal(await page.getAttribute('cd-app', 'data-nav'), 'full', 'in full until folded');
    // Each section a list named by its label, which shows.
    const lists = await page.evaluate(() => [...document.querySelectorAll('cd-nav .shell-pages .shell-nav-list')].map((ul) => {
      const label = ul.getAttribute('aria-labelledby');
      const el = label ? document.getElementById(label) : null;
      return [el?.textContent ?? '', [...ul.querySelectorAll('a')].map((a) => a.querySelector('.shell-nav-label')?.textContent), !el || !!el.getClientRects().length];
    }));
    assert.deepEqual(lists, SECTIONS.map(([s, p]) => [s, p, true]));
    assert.deepEqual(await page.getByRole('navigation', { name: 'Modules and settings' }).locator('a .shell-nav-label').allInnerTexts(), FOOT);
    // In keyboard order: the pages, the Now row (the block and the lights), then Modules and Settings.
    assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll('cd-nav :is(a, button):not(#shell-now *)')].map((el) => el.getAttribute('data-page') || el.className)),
      ['shell-brand', 'shell-search-btn', 'home', 'devices', 'lighting', 'cooling', 'audio', 'keyboard', 'performance', 'monitor', 'osd', 'games', 'profiles',
        'shell-now-sum', 'shell-now-power', 'modules', 'settings', 'shell-fold']);
    // The tall Now block isn't in the nav itself: its row opens it.
    assert.equal(await page.locator('cd-nav > .shell-nav > cd-now').count(), 0);
    const current = () => page.evaluate(() => [...document.querySelectorAll('cd-nav [aria-current="page"]')].map((a) => a.getAttribute('data-page')));
    assert.deepEqual(await current(), ['devices']);
    assert.equal(await title(page), 'Devices');

    await page.getByRole('navigation', { name: 'Pages' }).getByRole('link', { name: 'Cooling' }).click();
    await shows(page, 'cooling');
    assert.equal(await page.evaluate(() => location.hash), '#/cooling');
    assert.deepEqual(await current(), ['cooling']);
    assert.equal(await title(page), 'Cooling');
    assert.equal(await page.title(), 'Cooling – Candela');
    assert.equal(await focused(page), 'h1[page-title]: Cooling', 'the page’s title has the focus');
    // A page under another marks its parent: Device capture is in Modules.
    await page.evaluate(() => { location.hash = '#/modules/extensions/capture'; });
    await shows(page, 'capture');
    assert.deepEqual(await current(), ['modules']);
    // The on-screen display is a page of its own (its old address under Screens leads there).
    await page.evaluate(() => { location.hash = '#/screens/osd'; });
    await shows(page, 'osd');
    assert.equal(await page.evaluate(() => location.hash), '#/osd');
    assert.deepEqual(await current(), ['osd']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Settings keeps the main navigation: the pages stay, Settings marked; its seven tabs are in the page’s head, expanded and folded, at every width', async () => {
    const titles = CATEGORIES.map((c) => c.title);
    for (const width of [1100, 1280, 1920]) {
      for (const slim of [false, true]) {
        const { page, problems, context } = await h.page({ width, height: 900, api: pretend({ '/api/settings': { fps: 60, brightness: 1, demo: false } }) });
        await liveService(page);
        if (slim) await page.addInitScript(() => localStorage.setItem('candela.nav.slim', 'true'));
        await page.goto(`${h.url}/#/monitor/calculated`);
        await shows(page, 'monitor');
        const at = `${width} px${slim ? ', folded' : ''}`;
        await page.getByRole('navigation', { name: 'Modules and settings' }).getByRole('link', { name: 'Settings' }).click();
        await shows(page, 'settings');
        // The pages stay, Settings marked at the foot.
        assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll('cd-nav [aria-current="page"]')].map((a) => a.getAttribute('data-page'))), ['settings'], at);
        assert.equal(await page.getByRole('navigation', { name: 'Pages' }).locator('a[data-page]').count(), PAGES.length, at);
        // The page's tabs, in its header.
        const tabs = page.getByRole('navigation', { name: 'Settings categories' });
        assert.equal(await tabs.evaluate((n) => !n.closest('cd-nav') && !!n.closest('cd-page-header')), true, at);
        assert.deepEqual(await tabs.locator('a').allInnerTexts(), titles, at);
        assert.equal(await title(page), 'Settings');
        assert.ok(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth) <= 0, at);
        // A tab: marked, and the focus stays on it.
        await tabs.getByRole('link', { name: 'Connections' }).click();
        await until(page, () => !!document.querySelector('.st-board #setting-bind'));
        assert.equal(await page.evaluate(() => location.hash), '#/settings/connections');
        assert.equal(await tabs.locator('[aria-current="page"]').innerText(), 'Connections');
        assert.equal(await focused(page), 'a[tab]: Connections');
        assert.deepEqual(real(problems), [], at);
        await context.close();
      }
    }
  });

  test('the slim rail: the fold button folds the side nav to icons and back, this browser keeps the choice; tooltips name each item for the pointer and the keyboard; the badges show folded too', async () => {
    const status = { this_pc: true, version: '0.1.19', alerts: { active: [{ id: 'a1', name: 'Hot', notify: true, when: 'warn' }, { id: 'a2', name: 'Slow', notify: true, when: 'warn' }] } };
    const { page, problems, context } = await site('#/devices', { width: 1440, more: { '/api/status': () => status, '/api/update': { available: { version: '0.1.20' }, state: 'idle', package: {} } } });
    await shows(page, 'devices');
    const fold = page.locator('cd-nav [data-part="nav-fold"]');
    assert.equal(await fold.getAttribute('aria-label'), 'Collapse the sidebar');
    assert.equal(await fold.getAttribute('aria-expanded'), 'true');
    const navWidth = () => page.evaluate(() => Math.round(/** @type {Element} */ (document.querySelector('cd-nav')).getBoundingClientRect().width));
    assert.equal(await navWidth(), 240);
    await fold.click();
    await until(page, () => document.querySelector('cd-app')?.getAttribute('data-nav') === 'slim');
    assert.equal(await navWidth(), 60);
    assert.equal(await fold.getAttribute('aria-label'), 'Expand the sidebar');
    assert.equal(await page.evaluate(() => localStorage.getItem('candela.nav.slim')), 'true');
    // The names are hidden, not gone: every link keeps its name.
    assert.equal(await page.getByRole('link', { name: 'Cooling', exact: true }).isVisible(), true);
    assert.equal(await page.locator('cd-nav a[data-page="cooling"] .shell-nav-label').evaluate((e) => e.getBoundingClientRect().width), 1);
    // Monitor's count and Settings' dot, folded too.
    await page.getByRole('link', { name: 'Monitor, 2 alerts on', exact: true }).waitFor();
    await page.getByRole('link', { name: 'Settings, Version 0.1.20 is available', exact: true }).waitFor();
    assert.equal(await page.locator('cd-nav a[data-page="monitor"] .shell-count').isVisible(), true);
    assert.equal(await page.locator('cd-nav a[data-page="settings"] .shell-dot').isVisible(), true);
    // A tooltip beside the rail: its name, what it says, and its keys.
    const tip = page.locator('cd-nav .shell-tip');
    await page.locator('cd-nav a[data-page="monitor"]').hover();
    await until(page, () => !!document.querySelector('cd-nav .shell-tip')?.matches(':popover-open'));
    assert.equal((await tip.innerText()).replace(/\s+/g, ' ').trim(), 'Monitor 2 alerts on G M');
    const tipBox = await tip.evaluate((e) => e.getBoundingClientRect().left);
    assert.ok(tipBox >= 60, `the tooltip is beside the rail (${tipBox})`);
    await page.mouse.move(800, 500);
    await until(page, () => !document.querySelector('cd-nav .shell-tip')?.matches(':popover-open'));
    // The keyboard's focus shows it at once; Escape hides it and the focus stays.
    await page.locator('cd-page-header h1').focus();
    await page.keyboard.press('Shift+Tab');
    await until(page, () => !!document.querySelector('cd-nav .shell-tip')?.matches(':popover-open'));
    assert.equal((await tip.innerText()).trim(), 'Expand the sidebar');
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('cd-nav .shell-tip')?.matches(':popover-open'));
    assert.equal(await focused(page), 'button[nav-fold]: Expand the sidebar');
    // Kept: a new window opens folded, and Expand opens it in full again.
    await page.reload();
    await shows(page, 'devices');
    assert.equal(await page.getAttribute('cd-app', 'data-nav'), 'slim');
    await fold.click();
    await until(page, () => document.querySelector('cd-app')?.getAttribute('data-nav') === 'full');
    assert.equal(await page.evaluate(() => localStorage.getItem('candela.nav.slim')), null);
    assert.equal(await navWidth(), 240);
    // Below 1100 px the rail is the same at either choice.
    await fold.click();
    await page.setViewportSize({ width: 900, height: 900 });
    await until(page, () => document.querySelector('cd-app')?.getAttribute('data-layout') === 'rail');
    assert.equal(await page.getAttribute('cd-app', 'data-nav'), null);
    assert.equal(await navWidth(), 84);
    assert.equal(await page.locator('cd-nav [data-part="nav-fold"]').count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the Now row: the profile and what the lights do, the lights on and off beside it, at the brightness the service kept; it opens the whole Now block beside the nav, at the row, and Escape gives the focus back', async () => {
    for (const slim of [false, true]) {
      // The service keeps the brightness the lights come back to (0.4: set before they went off by a hotkey).
      const quick = (/** @type {{ body: any }} */ { body }) => ({ lighting: body.action === 'lighting_on', brightness: body.action === 'lighting_on' ? 0.4 : 0 });
      const { page, problems, context, calls } = await site('#/devices', {
        width: 1440,
        more: { '/api/status': { this_pc: true, version: '0.1.19', brightness: 0.8, active_profile: 'Default' }, 'PATCH /api/settings': {}, 'POST /api/quick': quick },
      });
      if (slim) {
        await page.locator('cd-nav [data-part="nav-fold"]').click();
        await until(page, () => document.querySelector('cd-app')?.getAttribute('data-nav') === 'slim');
      }
      await shows(page, 'devices');
      const opener = page.locator('cd-nav [popovertarget="shell-now"]');
      await until(page, () => /Default, Lighting 80 %/.test(document.querySelector('cd-nav [popovertarget="shell-now"]')?.getAttribute('aria-label') ?? ''));
      if (!slim) {
        assert.match(await page.locator('cd-nav .shell-now-sum').innerText(), /Default\s+Lighting 80 %/);
        const lights = page.getByRole('button', { name: 'Lights', exact: true });
        assert.equal(await lights.getAttribute('aria-pressed'), 'true');
        assert.equal(await page.locator('cd-nav .shell-now-power use').getAttribute('href'), '#i-lighting');
        await lights.click();
        await until(page, () => document.querySelector('cd-nav .shell-now-power')?.getAttribute('aria-pressed') === 'false');
        assert.match(await page.locator('cd-nav .shell-now-sum-sub').innerText(), /^Lights off$/);
        // A lamp, crossed out while the lights are off: not a sun and a moon, which look like light and dark.
        assert.equal(await page.locator('cd-nav .shell-now-power use').getAttribute('href'), '#i-lighting-off');
        await lights.click();
        await until(page, () => /Lighting 40\s?%/.test(document.querySelector('cd-nav .shell-now-sum')?.textContent ?? ''));
        await page.waitForTimeout(250);
        assert.deepEqual(calls.filter((c) => c.method !== 'GET').map((c) => `${c.method} ${c.path} ${JSON.stringify(c.body)}`),
          ['POST /api/quick {"action":"lighting_off"}', 'POST /api/quick {"action":"lighting_on"}']);
        // Search turns them off with the same crossed-out lamp.
        await page.keyboard.press('Control+k');
        await page.getByRole('combobox', { name: 'Search' }).pressSequentially('lights off');
        const option = page.getByRole('option', { name: /Turn the lights off/ });
        await option.waitFor();
        assert.equal(await option.locator('use').first().getAttribute('href'), '#i-lighting-off');
        await page.keyboard.press('Escape');
        await until(page, () => !document.querySelector('dialog[open]'));
      }
      if (slim) assert.equal(await opener.locator('use').first().getAttribute('href'), '#i-lighting');
      await opener.focus();
      await page.keyboard.press('Enter');
      await until(page, () => document.querySelector('[popovertarget="shell-now"]')?.getAttribute('aria-expanded') === 'true');
      const dialog = page.getByRole('dialog', { name: 'Now' });
      await dialog.locator('select').waitFor();
      assert.equal(await page.evaluate(() => !!document.activeElement?.closest('.shell-now-pop')), true, 'the focus is in the Now block');
      // Nothing of the block is lost: the profile, quick lighting, the lights, the brightness, the connection.
      for (const role of /** @type {const} */ ([['combobox', 'Profile'], ['group', 'Quick lighting'], ['switch', 'Lights'], ['slider', 'Brightness']])) {
        assert.equal(await dialog.getByRole(role[0], { name: role[1] }).count(), 1, role.join(' '));
      }
      assert.equal(await dialog.getByRole('link', { name: /^Service running · this PC$/ }).count(), 1);
      // Beside the nav, its foot level with the opener's, in the window.
      const r = await page.evaluate(() => {
        const box = (/** @type {string} */ s) => /** @type {Element} */ (document.querySelector(s)).getBoundingClientRect();
        return { pop: box('.shell-now-pop'), opener: box('cd-nav [popovertarget="shell-now"]'), nav: box('cd-nav') };
      });
      assert.ok(r.pop.left >= r.nav.right && r.pop.left <= r.nav.right + 12, `beside the nav (${r.pop.left})`);
      assert.ok(Math.abs(r.pop.bottom - r.opener.bottom) <= 1, `level with its opener (${r.pop.bottom}, ${r.opener.bottom})`);
      assert.ok(r.pop.top >= 0, 'in the window');
      await page.keyboard.press('Escape');
      await until(page, () => document.querySelector('[popovertarget="shell-now"]')?.getAttribute('aria-expanded') === 'false');
      assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('popovertarget')), 'shell-now', 'the focus is back on its opener');
      if (slim) await until(page, () => !!document.querySelector('cd-nav .shell-tip:popover-open'));
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });

  test('the machine the window controls: nothing on this PC with nothing linked; another computer named and marked Remote; with machines linked, a switcher listing them with their state', async () => {
    /** Sets the linked machines, as the linking feature will. @param {import('playwright-core').Page} page @param {unknown[]} list */
    const link = (page, list) => page.evaluate(async (l) => {
      const main = /** @type {HTMLScriptElement} */ (document.querySelector('script[src$="main.js"]')).src;
      (await import(new URL('./shell/machines.js', main).href)).setLinkedMachines(l);
    }, list);
    const now = Date.now();
    const FOUR = [
      { id: 'desk', name: 'Desk PC', address: 'http://192.168.1.21:7733/', online: true, lastSeen: now },
      { id: 'nas', name: 'Home server', address: 'http://192.168.1.5:7733/', online: true, lastSeen: now },
      { id: 'lan', name: 'LAN party rig', address: 'http://192.168.1.40:7733/', online: false, lastSeen: now - 3 * 3600e3 },
      { id: 'htpc', name: 'Living room HTPC', address: 'http://192.168.1.33:7733/', online: true, lastSeen: now },
    ];
    const machine = (/** @type {import('playwright-core').Page} */ page) => page.locator('cd-nav [data-part="machine"]');

    // This PC, nothing linked: nothing at all.
    let { page, problems, context } = await site('#/cooling');
    await shows(page, 'cooling');
    assert.equal(await machine(page).count(), 0);
    assert.equal(await page.locator('cd-nav .shell-machine-dot').count(), 0);
    // One linked: the switcher, This PC checked, the other one, and where machines are linked.
    await link(page, FOUR.slice(0, 1));
    await machine(page).waitFor();
    assert.equal(await machine(page).getAttribute('aria-label'), 'This window controls this PC. Switch to another machine');
    await machine(page).click();
    const menu = page.getByRole('menu', { name: 'Machines' });
    await menu.waitFor();
    assert.deepEqual(await menu.getByRole('menuitemradio').evaluateAll((l) => l.map((i) => `${/** @type {HTMLElement} */ (i).innerText.replace(/\s+/g, ' ').trim()}${i.getAttribute('aria-checked') === 'true' ? ' (checked)' : ''}`)),
      ['This PC Online (checked)', 'Desk PC Online']);
    assert.equal(await menu.getByRole('menuitemradio', { name: /Desk PC/ }).getAttribute('href'), 'http://192.168.1.21:7733/');
    assert.equal(await menu.getByRole('menuitem', { name: 'Other computers and phones' }).getAttribute('href'), '#/settings/connections/pairing');
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('.kit-pop-menu:popover-open'));
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('data-part')), 'machine', 'the focus is back on the switcher');
    // Four, one offline: its state and when it was last seen; folded, one button with the same menu.
    await link(page, FOUR);
    await page.locator('cd-nav [data-part="nav-fold"]').click();
    await until(page, () => document.querySelector('cd-app')?.getAttribute('data-nav') === 'slim');
    const w = await machine(page).evaluate((e) => Math.round(e.getBoundingClientRect().width));
    assert.equal(w, 40, 'an icon in the slim rail');
    await machine(page).click();
    await menu.waitFor();
    assert.deepEqual(await menu.getByRole('menuitemradio').evaluateAll((l) => l.map((i) => i.querySelector('.kit-menu-detail')?.textContent)),
      ['Online', 'Online', 'Online', 'Offline · last seen 3 hours ago', 'Online']);
    assert.deepEqual(await menu.locator('.kit-menu-dot').evaluateAll((l) => l.map((d) => d.getAttribute('data-tone'))), ['ok', 'ok', 'ok', 'off', 'ok']);
    await page.keyboard.press('Escape');
    assert.deepEqual(real(problems), []);
    await context.close();

    // Another computer, nothing linked: its name (the address it was reached at), marked Remote, above the search.
    ({ page, problems, context } = await site('#/cooling', { more: { '/api/status': { this_pc: false, version: '0.1.19' } } }));
    await shows(page, 'cooling');
    await machine(page).waitFor();
    assert.equal((await machine(page).innerText()).replace(/\s+/g, ' ').trim(), '127.0.0.1 Remote');
    assert.equal(await machine(page).getAttribute('title'), 'This window controls 127.0.0.1, another computer');
    assert.equal(await machine(page).evaluate((e) => !!(e.compareDocumentPosition(/** @type {Element} */ (document.querySelector('cd-nav [data-part="search"]'))) & Node.DOCUMENT_POSITION_FOLLOWING)), true);
    // Its lights can't be switched from here; the Now row says so.
    assert.equal(await page.locator('cd-nav .shell-now-power').isDisabled(), true);
    // Folded: a mark on the brand, its tooltip and name say which machine.
    await page.locator('cd-nav [data-part="nav-fold"]').click();
    await until(page, () => document.querySelector('cd-app')?.getAttribute('data-nav') === 'slim');
    assert.equal(await machine(page).count(), 0);
    assert.equal(await page.locator('cd-nav .shell-brand .shell-machine-dot').isVisible(), true);
    assert.equal(await page.locator('cd-nav .shell-brand').getAttribute('aria-label'), 'Candela, Home. This window controls 127.0.0.1, another computer');
    await page.locator('cd-nav .shell-brand').hover();
    await until(page, () => !!document.querySelector('cd-nav .shell-tip')?.matches(':popover-open'));
    assert.equal((await page.locator('cd-nav .shell-tip').innerText()).replace(/\s+/g, ' ').trim(), '127.0.0.1 Remote');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the header: breadcrumbs to the page above, the title in one place, the page’s actions and tabs', async () => {
    const { page, problems, context } = await site('#/osd');
    await shows(page, 'osd');
    const crumbs = page.getByRole('navigation', { name: 'Breadcrumb' });
    // A page of its own: no breadcrumbs.
    assert.equal(await crumbs.getByRole('link').count(), 0);
    assert.equal(await title(page), 'On-screen display');
    assert.equal(await page.title(), 'On-screen display – Candela');
    const place = () => page.locator('cd-page-header h1').evaluate((e) => { const r = e.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.top)]; });
    const osd = await place();
    // Something in the page hidden or shown has the header look again (a view may have taken another's place): the same head is left as it is.
    const writes = await page.evaluate(async () => {
      const look = new MutationObserver(() => {});
      look.observe(/** @type {Element} */ (document.querySelector('cd-page-header')), { subtree: true, childList: true, attributes: true });
      const el = document.createElement('p');
      document.querySelector('#main > *')?.append(el);
      for (const v of [true, false, true]) {
        el.hidden = v;
        await new Promise((ok) => requestAnimationFrame(() => setTimeout(ok)));
      }
      el.remove();
      const n = look.takeRecords().filter((m) => !(/** @type {Element} */ (m.target).closest('.shell-actions'))).length;
      look.disconnect();
      return n;
    });
    assert.equal(writes, 0);
    // Monitor: no breadcrumbs and no tabs, its actions in the header (the time span, the panels, the alerts); the title stays put.
    await page.evaluate(() => { location.hash = '#/monitor/calculated'; });
    await shows(page, 'monitor');
    assert.equal(await crumbs.getByRole('link').count(), 0);
    assert.deepEqual(await place(), osd);
    assert.equal(await page.locator('cd-page-header [data-part="tabs"] a').count(), 0);
    assert.equal(await page.locator('cd-page-header .mon-head cd-segmented').count(), 1);
    assert.equal(await page.locator('cd-page-header .mon-head cd-mon-alerts-item').count(), 1);
    assert.equal(await page.title(), 'Calculated – Monitor – Candela');
    // Device capture, under Modules; that crumb opens the Modules page.
    await page.evaluate(() => { location.hash = '#/modules/extensions/capture'; });
    await shows(page, 'capture');
    assert.deepEqual(await crumbs.getByRole('link').evaluateAll((l) => l.map((a) => `${a.textContent} ${a.getAttribute('href')}`)),
      ['Modules #/modules']);
    assert.deepEqual(await place(), osd);
    await crumbs.getByRole('link', { name: 'Modules' }).click();
    await shows(page, 'modules');
    assert.equal(await title(page), 'Modules');
    assert.equal(await page.getByText('No such module').count(), 0);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the rail: icons with short labels; Now opens from its button, takes the focus, and Escape gives it back', async () => {
    const { page, problems, context } = await site('#/devices', { width: 900, height: 1000 });
    await shows(page, 'devices');
    assert.equal(await page.getAttribute('cd-app', 'data-layout'), 'rail');
    const items = await page.locator('cd-nav a[data-part="nav-item"]').evaluateAll((l) => l.map((a) => {
      const r = a.getBoundingClientRect();
      return { label: a.querySelector('.shell-nav-label')?.textContent, w: Math.round(r.width), h: Math.round(r.height), shown: !!a.querySelector('.shell-nav-label')?.getClientRects().length };
    }));
    assert.deepEqual(items.map((i) => i.label), [...PAGES, ...FOOT]);
    for (const i of items) assert.ok(i.shown && i.h >= 44 && i.w >= 44, `${i.label}: ${i.w} × ${i.h}`);
    // The sections' names are for screen readers here: a line stands in their place.
    assert.deepEqual(await page.locator('cd-nav .shell-nav-section').evaluateAll((l) => l.map((p) => Math.round(p.getBoundingClientRect().width))), [1, 1, 1]);
    assert.equal(await page.locator('cd-nav > .shell-nav > cd-now').count(), 0, 'no Now block in the rail itself');

    const button = page.getByRole('button', { name: 'Profile, quick lighting, brightness and status' });
    const open = () => page.evaluate(() => !!document.querySelector('.shell-now-pop')?.matches(':popover-open'));
    await button.focus();
    await page.keyboard.press('Enter');
    await until(page, () => !!document.querySelector('.shell-now-pop')?.matches(':popover-open'));
    // The popover says it opened a moment later (its toggle event): then the button and the focus follow.
    await until(page, () => document.querySelector('.shell-now-btn')?.getAttribute('aria-expanded') === 'true');
    assert.equal(await page.evaluate(() => !!document.activeElement?.closest('.shell-now-pop')), true, 'the focus is in the Now block');
    assert.equal(await page.getByRole('dialog', { name: 'Now' }).locator('select').count(), 1);
    await page.keyboard.press('Escape');
    await until(page, () => document.querySelector('.shell-now-btn')?.getAttribute('aria-expanded') === 'false');
    assert.equal(await focused(page), 'button[now-row]: Profile, quick lighting, brightness and status');
    // Opening a page closes it.
    await button.click();
    await until(page, () => !!document.querySelector('.shell-now-pop')?.matches(':popover-open'));
    await page.evaluate(() => { location.hash = '#/games'; });
    await shows(page, 'games');
    assert.equal(await open(), false);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the rail in a short window: icons alone, every page in view with its name in the tooltip; shorter still, the edge fades while more lies below', async () => {
    const { page, problems, context } = await site('#/devices', { width: 900, height: 700 });
    await shows(page, 'devices');
    assert.equal(await page.getAttribute('cd-app', 'data-layout'), 'rail');
    const items = await page.locator('cd-nav a[data-part="nav-item"]').evaluateAll((l) => l.map((a) => {
      const r = a.getBoundingClientRect();
      return { page: a.getAttribute('data-page'), bottom: r.bottom, label: Math.round(/** @type {Element} */ (a.querySelector('.shell-nav-label')).getBoundingClientRect().width) };
    }));
    assert.equal(items.at(-1)?.page, 'settings');
    for (const i of items) assert.ok(i.bottom <= 700 && i.label === 1, `${i.page}: ends at ${i.bottom}, label ${i.label} px wide`);
    assert.equal(await page.locator('cd-nav .shell-nav').evaluate((n) => n.scrollHeight <= n.clientHeight), true, 'nothing to scroll');
    await page.getByRole('link', { name: 'Settings', exact: true }).waitFor();
    await page.locator('cd-nav a[data-page="games"]').hover();
    await until(page, () => !!document.querySelector('cd-nav .shell-tip')?.matches(':popover-open'));
    assert.equal((await page.locator('cd-nav .shell-tip').innerText()).replace(/\s+/g, ' ').trim(), 'Games G G');
    // Shorter still it scrolls: the lower edge fades until the end.
    await page.setViewportSize({ width: 900, height: 520 });
    await until(page, () => !!document.querySelector('cd-nav .shell-nav[data-more]'));
    await page.locator('cd-nav .shell-nav').evaluate((n) => n.scrollTo(0, n.scrollHeight));
    await until(page, () => !document.querySelector('cd-nav .shell-nav[data-more]'));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a phone: the keyboard’s focus, going back up a long page, never hides under the top bar or the tab bar', async () => {
    for (const [hash, pageName] of [['#/settings/general', 'settings'], ['#/settings/this-pc', 'settings']]) {
      const { page, problems, context } = await site(hash, { width: 390, height: 600 });
      await shows(page, pageName);
      await page.waitForFunction(() => document.documentElement.scrollHeight > innerHeight + 300, undefined, { timeout: 8000 });
      await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight));
      await page.locator('#main').focus();
      await page.keyboard.press('End');
      const hidden = [];
      let checked = 0;
      for (let i = 0; i < 40; i++) {
        await page.keyboard.press('Shift+Tab');
        const r = await page.evaluate(() => {
          const el = document.activeElement;
          if (!el || !el.closest('#main')) return null;
          const box = el.getBoundingClientRect();
          return { top: box.top, bottom: box.bottom, name: el.getAttribute('aria-label') || el.textContent?.trim().slice(0, 30) };
        });
        if (r) checked++;
        if (r && r.bottom > r.top && (r.top < 53 - 1 || r.bottom > 600 - 64 + 1)) hidden.push(`${r.name}: ${Math.round(r.top)}–${Math.round(r.bottom)}`);
      }
      assert.ok(checked > 10, `${hash}: ${checked} stops in the page`);
      assert.deepEqual(hidden, []);
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });

  test('a phone: the top bar (back, title, search), the tab bar, and More with the other pages and the Now block', async () => {
    const { page, problems, context } = await site('#/modules/extensions/capture', { width: 390, height: 844, touch: true });
    await shows(page, 'capture');
    assert.equal(await page.getAttribute('cd-app', 'data-layout'), 'phone');
    assert.equal(await page.locator('cd-nav').isVisible(), false);
    const bar = page.locator('cd-top-bar');
    assert.equal(await bar.locator('.shell-top-title').innerText(), 'Device capture');
    const back = bar.getByRole('link', { name: 'Back: Modules' });
    assert.equal(await back.getAttribute('href'), '#/modules');
    assert.equal(await bar.getByRole('button', { name: 'Search' }).count(), 1);
    const tabs = page.getByRole('navigation', { name: 'Pages' }).filter({ has: page.locator('.shell-tab') });
    assert.deepEqual(await tabs.locator('.shell-tab > span:not(.vh, .shell-dot)').allInnerTexts(), ['Home', 'Devices', 'Lighting', 'Cooling', 'More']);
    // Every target of the bars is 44 px or more.
    const small = await page.evaluate(() => [...document.querySelectorAll('cd-top-bar :is(a, button), cd-tab-bar :is(a, button)')]
      .map((el) => ({ el: el.getAttribute('aria-label') || el.textContent?.trim(), r: el.getBoundingClientRect() }))
      .filter((x) => x.r.width < 44 || x.r.height < 44).map((x) => `${x.el}: ${Math.round(x.r.width)} × ${Math.round(x.r.height)}`));
    assert.deepEqual(small, []);
    // More: marked, as Device capture is under Modules, which is in it.
    const more = page.locator('.shell-more-btn');
    assert.equal(await more.getAttribute('data-current'), '');
    assert.equal(await page.getByRole('button', { name: 'More, Modules', exact: true }).count(), 1);

    await more.click();
    const sheet = page.getByRole('dialog', { name: 'More pages' });
    await sheet.waitFor();
    await until(page, () => document.querySelector('.shell-more-btn')?.getAttribute('aria-expanded') === 'true');
    // The pages the tab bar hasn't, under their sections, then Modules and Settings.
    assert.deepEqual(await sheet.locator('a[data-part="nav-item"] .shell-nav-label').allInnerTexts(), ['Audio', 'Keybinds', 'Performance', 'Monitor', 'On-screen display', 'Games', 'Profiles', ...FOOT]);
    assert.deepEqual(await sheet.locator('.shell-nav-section').allInnerTexts(), ['Hardware', 'System', 'Automation']);
    assert.equal(await sheet.getByRole('list', { name: 'System' }).getByRole('link').count(), 3);
    assert.equal(await sheet.locator('a[aria-current="page"]').getAttribute('data-page'), 'modules');
    assert.equal(await sheet.locator('cd-now select').count(), 1, 'the Now block is in it');
    await page.keyboard.press('Escape');
    await sheet.waitFor({ state: 'hidden' });
    await until(page, () => document.querySelector('.shell-more-btn')?.getAttribute('aria-expanded') === 'false');
    assert.equal(await page.evaluate(() => !!document.activeElement?.closest('.shell-more-btn')), true, 'the focus is back on More');

    await more.click();
    await sheet.waitFor();
    await sheet.getByRole('link', { name: 'Monitor' }).click();
    await shows(page, 'monitor');
    await sheet.waitFor({ state: 'hidden' });
    assert.equal(await bar.locator('.shell-top-title').innerText(), 'Monitor');
    assert.equal(await bar.getByRole('link', { name: 'Candela, Home' }).count(), 1, 'a page of its own: no back, the brand');

    await tabs.getByRole('link', { name: 'Cooling' }).click();
    await shows(page, 'cooling');
    assert.equal(await tabs.locator('[aria-current="page"]').getAttribute('data-page'), 'cooling');
    assert.equal(await more.getAttribute('data-current'), null);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the Now block: the profile on, another one switched to, the brightness, the lights off and on again, the connection', async () => {
    const profiles = { active: 'Default', selected: 'Default', profiles: ['Default', 'Night'] };
    const { page, problems, context, calls } = await site('#/devices', {
      more: {
        '/api/profiles': () => profiles,
        'POST /api/profiles/Night/activate': () => { profiles.active = 'Night'; profiles.selected = 'Night'; return {}; },
        '/api/status': { this_pc: true, version: '0.1.19', brightness: 0.8, active_profile: 'Default' },
        'PATCH /api/settings': {},
        // The service keeps the brightness the lights come back to.
        'POST /api/quick': (/** @type {{ body: any }} */ { body }) => ({ lighting: body.action === 'lighting_on', brightness: body.action === 'lighting_on' ? 0.5 : 0 }),
      },
    });
    await shows(page, 'devices');
    // The block lives in a popover the compact Now row opens.
    await page.locator('cd-nav .shell-now-sum').click();
    const now = page.locator('cd-nav #shell-now cd-now');
    await now.waitFor();
    const select = now.getByRole('combobox', { name: 'Profile' });
    await until(page, () => /** @type {HTMLSelectElement | null} */ (document.querySelector('cd-nav cd-now select'))?.value === 'Default');
    assert.deepEqual(await select.locator('option').allInnerTexts(), ['Default', 'Night']);
    await select.selectOption('Night');
    await until(page, () => /** @type {HTMLSelectElement | null} */ (document.querySelector('cd-nav cd-now select'))?.value === 'Night');
    assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/api/profiles/Night/activate'));

    const number = now.getByRole('spinbutton', { name: 'Brightness in percent' });
    assert.equal(await number.inputValue(), '80');
    await number.fill('50');
    await number.press('Enter');
    const patches = () => calls.filter((c) => c.method === 'PATCH' && c.path === '/api/settings').map((c) => JSON.stringify(c.body));
    await until(page, () => true);
    await page.waitForTimeout(300);
    assert.deepEqual(patches(), ['{"brightness":0.5}']);
    const lights = now.getByRole('switch', { name: 'Lights' });
    assert.equal(await lights.isChecked(), true);
    await lights.click();
    await page.waitForTimeout(250);
    assert.equal(await lights.isChecked(), false);
    assert.equal(await number.inputValue(), '0');
    await lights.click();
    await page.waitForTimeout(250);
    assert.equal(await lights.isChecked(), true);
    assert.equal(await number.inputValue(), '50', 'back to the level before');
    assert.deepEqual(patches(), ['{"brightness":0.5}']);
    assert.deepEqual(calls.filter((c) => c.path === '/api/quick').map((c) => c.body.action), ['lighting_off', 'lighting_on']);

    const conn = now.getByRole('link', { name: /^Service running · this PC$/ });
    assert.equal(await conn.getAttribute('href'), '#/settings/general/about-version');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the monitors’ brightness in the Now block: asked for when it opens, a slider each and one for all, the newest value sent, a silent one said', async () => {
    const list = [
      { id: 'one', name: 'Ultrawide', hdr: true, level: 70, error: null },
      { id: 'two', name: 'Side', hdr: false, level: 40, error: null },
      { id: 'tv', name: 'Television', hdr: false, level: null, error: 'the monitor doesn\'t answer' },
    ];
    let slow = 0;
    let fails = false;
    const { page, problems, context, calls, live } = await site('#/devices', {
      more: {
        '/api/displays/brightness': async (/** @type {any} */ { method, body }) => {
          if (method === 'PUT') {
            await new Promise((r) => { setTimeout(r, slow); });
            if (fails) return reply(409, { error: 'the monitor doesn\'t answer' });
            for (const m of list) if (m.level !== null && (body.id === undefined || body.id === m.id)) m.level = body.level;
          }
          return { supported: true, monitors: list };
        },
      },
    });
    await shows(page, 'devices');
    const asked = () => calls.filter((c) => c.path === '/api/displays/brightness').map((c) => `${c.method}${c.body ? ` ${JSON.stringify(c.body)}` : ''}`);
    assert.deepEqual(asked(), [], 'no monitor is asked before anybody looks');
    await page.locator('cd-nav .shell-now-sum').click();
    const block = page.locator('cd-nav cd-monitors');
    await block.locator('[data-monitor="one"] input.num').waitFor();
    const levels = () => block.locator('[data-monitor]').evaluateAll((rows) => rows.map((r) => /** @type {HTMLInputElement | null} */ (r.querySelector('input.num'))?.value ?? r.querySelector('.shell-monitors-none')?.textContent));
    assert.deepEqual(await levels(), ['55', '70', '40', 'No answer']);
    assert.equal(await block.locator('small').count(), 1, 'the one in HDR says so');
    await until(page, () => true);

    // While one request is out, only the newest value waits.
    slow = 150;
    await block.getByRole('slider', { name: 'Side: brightness' }).evaluate((el) => {
      for (const v of ['0.5', '0.6', '0.65']) { /** @type {HTMLInputElement} */ (el).value = v; el.dispatchEvent(new Event('input', { bubbles: true })); }
    });
    assert.equal((await levels())[2], '65', 'shown at once');
    await page.waitForTimeout(500);
    assert.deepEqual(asked().filter((a) => a.startsWith('PUT')), ['PUT {"id":"two","level":50}', 'PUT {"id":"two","level":65}']);
    slow = 0;
    const all = block.getByRole('spinbutton', { name: 'All: brightness in percent' });
    await all.fill('30');
    await all.press('Enter');
    await until(page, () => [...document.querySelectorAll('cd-nav [data-monitor] input.num')].every((i) => /** @type {HTMLInputElement} */ (i).value === '30'));
    assert.equal(asked().at(-1), 'PUT {"level":30}');

    // A hotkey or a profile changed them.
    live.send({ type: 'monitors', monitors: list.map((m) => ({ ...m, level: m.level === null ? null : 80 })) });
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('cd-nav [data-monitor="two"] input.num'))?.value === '80');

    // One that stops answering: said, and what it has shows again.
    fails = true;
    list[1] = { ...list[1], level: null, error: 'the monitor doesn\'t answer' };
    const side = block.getByRole('spinbutton', { name: 'Side: brightness in percent' });
    await side.fill('10');
    await side.press('Enter');
    await until(page, () => document.querySelector('cd-nav [data-monitor="two"] .shell-monitors-none')?.textContent === 'No answer');
    // Search finds them, and opens the block.
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('cd-nav .shell-now-pop:popover-open'));
    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog', { name: 'Search' });
    await dialog.waitFor();
    await page.keyboard.type('monitor bright');
    await dialog.getByRole('option').filter({ hasText: 'Monitor brightness' }).click({ timeout: 5000 });
    await until(page, () => !!document.querySelector('cd-nav .shell-now-pop:popover-open'));
    assert.ok(await block.isVisible());
    // On Home too, whose own controls take the place of the row: it opens at the navigation's foot.
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('cd-nav .shell-now-pop:popover-open'));
    await page.evaluate(() => { /** @type {HTMLElement} */ (document.querySelector('cd-nav .shell-now-row')).style.display = 'none'; });
    await page.keyboard.press('Control+k');
    await dialog.waitFor();
    await page.keyboard.type('monitor bright');
    await dialog.getByRole('option').filter({ hasText: 'Monitor brightness' }).click({ timeout: 5000 });
    await until(page, () => !!document.querySelector('cd-nav .shell-now-pop:popover-open'));
    await until(page, () => {
      const end = (/** @type {string} */ sel) => document.querySelector(sel)?.getBoundingClientRect().bottom ?? 0;
      return Math.abs(end('cd-nav .shell-now-pop') - end('cd-nav .shell-nav-end')) < 2;
    });
    assert.deepEqual(real(problems).filter((p) => !/409/.test(String(p))), []);
    assert.deepEqual(await unnamedControls(page), []);
    await context.close();

    // Another computer can't set them: nothing there.
    const phone = await site('#/devices', { more: { '/api/status': { this_pc: false, version: '0.1.19', brightness: 0.8, active_profile: 'Default' }, '/api/displays/brightness': { supported: true, monitors: list } } });
    await shows(phone.page, 'devices');
    await phone.page.locator('cd-nav .shell-now-sum').click();
    await until(phone.page, () => !!document.querySelector('cd-nav cd-now .shell-now-bright'));
    await phone.page.waitForTimeout(400);
    assert.equal(await phone.page.locator('.shell-monitors').count(), 0);
    await phone.context.close();
  });

  test('quick lighting: a look covers the profile without changing it, the block says so, Back brings the profile back, Add to effects makes it a layer', async () => {
    /** @type {any} */
    let quick = null;
    const profiles = () => ({ active: 'Default', selected: 'Default', profiles: ['Default'], quick });
    const scene = { layers: [{ name: 'Mine', enabled: true, effect: { type: 'solid', color: '#ff0000' } }], reactions: [] };
    const { page, problems, context, calls, live } = await site('#/devices', {
      more: {
        '/api/profiles': () => profiles(),
        '/api/effects': { effects: [
          { kind: 'solid', name: 'Solid colour', example: { type: 'solid', color: '#ff7800' } },
          { kind: 'rainbow_wave', name: 'Rainbow wave', example: { type: 'rainbow_wave', speed: 0.25 } },
          { kind: 'breathing', name: 'Breathing', example: { type: 'breathing', colors: ['#00a0ff'], period: 4 } },
        ] },
        'GET /api/lighting/quick': () => ({ quick, profile: 'Default' }),
        'PUT /api/lighting/quick': (/** @type {any} */ r) => { quick = r.body; return { quick, profile: 'Default' }; },
        'DELETE /api/lighting/quick': () => { quick = null; return { quick, profile: 'Default' }; },
        'GET /api/scene': () => scene,
        'PUT /api/scene': (/** @type {any} */ r) => { scene.layers = r.body.layers; return { ok: true }; },
        '/api/status': { this_pc: true, version: '0.1.19', brightness: 1, active_profile: 'Default' },
      },
    });
    await shows(page, 'devices');
    await page.locator('cd-nav .shell-now-sum').click();
    const block = page.locator('cd-nav #shell-now cd-now');
    const looks = block.getByRole('group', { name: 'Quick lighting' });
    await looks.getByRole('button', { name: 'Default’s own lighting' }).waitFor();
    // Only the effects the service has: no Spectrum cycle or Watercolour here.
    assert.deepEqual(await looks.locator('.shell-quick-look').evaluateAll((l) => l.map((b) => b.getAttribute('aria-label'))),
      ['Default’s own lighting', 'Rainbow wave', 'Breathing, blue']);
    assert.equal(await looks.getByRole('button', { name: 'Default’s own lighting' }).getAttribute('aria-pressed'), 'true');

    await looks.getByRole('button', { name: 'Rainbow wave' }).click();
    await until(page, () => document.querySelector('cd-nav [data-role="quick-state"]')?.textContent?.includes('Rainbow wave'));
    const put = calls.find((c) => c.method === 'PUT' && c.path === '/api/lighting/quick');
    assert.deepEqual(put?.body, { name: 'Rainbow wave', effect: { type: 'rainbow_wave', speed: 0.25 } }, 'the catalog’s example, as the thumbnail shows it');
    assert.equal(await looks.getByRole('button', { name: 'Rainbow wave' }).getAttribute('aria-pressed'), 'true');
    assert.equal(await block.getByRole('status').innerText(), 'Quick lighting: Rainbow wave');
    // The profile isn't touched: nothing is saved into it.
    assert.equal(calls.filter((c) => c.method !== 'GET' && /^\/api\/(profiles|scene)/.test(c.path)).length, 0);

    // Breathing takes the colour picked; a colour on its own covers everything in it.
    await looks.getByRole('button', { name: 'Breathing, blue' }).click();
    await until(page, () => document.querySelector('cd-nav [data-role="quick-state"]')?.textContent?.includes('Breathing'));
    await looks.getByRole('button', { name: 'Red' }).click();
    await until(page, () => document.querySelector('cd-nav [data-role="quick-state"]')?.textContent?.includes('Breathing, red'));
    assert.deepEqual(quick.effect, { type: 'breathing', colors: ['#ff2020'], period: 4 });
    await looks.getByRole('button', { name: 'Default’s own lighting' }).click();
    await until(page, () => !document.querySelector('cd-nav [data-role="quick-state"]'));
    await looks.getByRole('button', { name: 'Green' }).click();
    await until(page, () => document.querySelector('cd-nav [data-role="quick-state"]')?.textContent?.includes('Green'));
    assert.deepEqual(quick.effect, { type: 'solid', color: '#20e060' });

    // The live status says what covers (another window picked it): every block follows.
    live.send({ type: 'status', profile: { active: 'Default', selected: 'Default', quick: { name: 'Rainbow wave', effect: { type: 'rainbow_wave' } } } });
    await until(page, () => document.querySelector('cd-nav [data-role="quick-state"]')?.textContent?.includes('Rainbow wave'));
    quick = { name: 'Rainbow wave', effect: { type: 'rainbow_wave' } };

    // Back to the profile.
    await block.getByRole('button', { name: 'Back to Default' }).click();
    await until(page, () => !document.querySelector('cd-nav [data-role="quick-state"]'));
    assert.ok(calls.some((c) => c.method === 'DELETE' && c.path === '/api/lighting/quick'));
    assert.equal(quick, null);

    // Add to effects: a layer on top of the profile's, and the cover ends.
    await looks.getByRole('button', { name: 'Rainbow wave' }).click();
    await until(page, () => !!document.querySelector('cd-nav [data-role="quick-keep"]'));
    await block.getByRole('button', { name: 'Add to effects' }).click();
    await until(page, () => !document.querySelector('cd-nav [data-role="quick-state"]'));
    assert.deepEqual(scene.layers.map((l) => l.name), ['Mine', 'Rainbow wave']);
    assert.deepEqual(scene.layers[1].effect, { type: 'rainbow_wave', speed: 0.25 });
    assert.equal(quick, null);
    await page.getByText('Rainbow wave is a layer of Default now.').waitFor();
    // Undo takes it away again.
    await page.getByRole('button', { name: 'Undo' }).click();
    await until(page, () => true);
    await page.waitForTimeout(200);
    assert.deepEqual(scene.layers.map((l) => l.name), ['Mine']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('quick lighting in the accent colour: first in the row, for everything or for Breathing; its pictures follow when the accent changes', async () => {
    /** @type {any} */
    let quick = null;
    let accent = '#2f5bff';
    const appearance = () => ({
      mode: 'system', light: 'candela-light', dark: 'candela-dark', light_from: '07:00', dark_from: '19:00', accent: 'theme', exact: [], custom_css: true,
      lighting_from_theme: false, density: 'comfortable', parts: {}, system: { dark: null, accent: null, high_contrast: null }, lighting: null, led_accent: accent,
    });
    const { page, problems, context, live } = await site('#/devices', {
      more: {
        'GET /api/appearance': () => appearance(),
        '/api/effects': { effects: [
          { kind: 'solid', name: 'Solid colour', example: { type: 'solid', color: '#ff7800' } },
          { kind: 'breathing', name: 'Breathing', example: { type: 'breathing', colors: ['#00a0ff'], period: 4 } },
        ] },
        'GET /api/lighting/quick': () => ({ quick, profile: 'Default' }),
        // The service says `accent` for every look, not only for one in it.
        'PUT /api/lighting/quick': (/** @type {any} */ r) => { quick = { accent: false, ...r.body }; return { quick, profile: 'Default' }; },
      },
    });
    await shows(page, 'devices');
    await page.locator('cd-nav .shell-now-sum').click();
    const block = page.locator('cd-nav #shell-now cd-now');
    const says = (/** @type {string} */ text) => page.waitForFunction((t) => document.querySelector('cd-nav [data-role="quick-state"]')?.textContent?.includes(t), text, { timeout: 4000 });
    const swatch = block.getByRole('button', { name: 'Accent colour', exact: true });
    await swatch.waitFor();
    // First, then White; one line of swatches of the same size, with the last inside the block.
    const row = await block.locator('.shell-quick-colours > *').evaluateAll((all) => all.map((b) => {
      const r = b.getBoundingClientRect();
      return { name: b.getAttribute('aria-label') || b.textContent?.trim(), top: Math.round(r.top), width: Math.round(r.width), right: r.right, end: b.parentElement?.getBoundingClientRect().right ?? 0 };
    }));
    assert.deepEqual(row.map((b) => b.name), ['Accent colour', 'White', 'Red', 'Orange', 'Green', 'Blue', 'Purple', 'Another colour']);
    assert.equal(new Set(row.map((b) => `${b.top} ${b.width}`)).size, 1, JSON.stringify(row));
    assert.ok(row[7].right <= row[7].end + 0.5);
    assert.equal(await swatch.locator('i').evaluate((i) => getComputedStyle(i).getPropertyValue('--sw')), '#2f5bff');

    await swatch.click();
    await says('Accent colour');
    assert.deepEqual(quick, { name: 'Accent colour', effect: { type: 'solid', color: '#2f5bff' }, accent: true });
    assert.equal(await swatch.getAttribute('aria-pressed'), 'true');
    assert.equal(await block.getByRole('button', { name: 'Blue', exact: true }).getAttribute('aria-pressed'), 'false', 'though it is the same blue now');
    // Breathing keeps the accent as its colour, and says so.
    await block.getByRole('button', { name: 'Breathing, accent colour' }).click();
    await says('Breathing, accent colour');
    assert.deepEqual(quick, { name: 'Breathing, accent colour', effect: { type: 'breathing', colors: ['#2f5bff'], period: 4 }, accent: true });

    // The accent changes (another theme, somewhere): the swatch and Breathing's picture follow.
    accent = '#ff2020';
    live.send({ type: 'appearance', appearance: appearance() });
    await page.waitForFunction(() => {
      const i = document.querySelector('cd-nav .shell-quick-accent > i');
      const c = /** @type {HTMLCanvasElement | null} */ (document.querySelector('cd-nav .shell-quick-look[data-look="breathing"] canvas'));
      const px = c?.getContext('2d')?.getImageData(c.width >> 1, c.height >> 1, 1, 1).data;
      return !!i && getComputedStyle(i).getPropertyValue('--sw') === '#ff2020' && !!px && px[0] > 40 && px[2] < px[0] / 2;
    }, undefined, { timeout: 4000 });
    // Another colour is just that again.
    await block.getByRole('button', { name: 'Green', exact: true }).click();
    await says('Breathing, green');
    assert.deepEqual([quick.accent, quick.effect.colors], [false, ['#20e060']]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('search: Ctrl+K; what is typed finds pages and settings; the arrows choose and the page loads ahead; Enter opens it; Escape gives the focus back', async () => {
    const { page, problems, context } = await site('#/devices');
    await shows(page, 'devices');
    await page.locator('cd-page-header h1').focus();
    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog', { name: 'Search' });
    await dialog.waitFor();
    const box = dialog.getByRole('combobox', { name: 'Search' });
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('role')), 'combobox');
    // Nothing typed: the pages, with their keys.
    assert.deepEqual((await dialog.getByRole('option').allInnerTexts()).slice(0, 2).map((s) => s.replace(/\s+/g, ' ').trim()), ['Home G H', 'Devices G D']);

    const asked = () => h.requests.filter((r) => r.path === '/js/pages/games.js').length;
    const before = asked();
    await page.keyboard.type('gam');
    await until(page, () => document.querySelector('[role="option"][aria-selected="true"] .shell-palette-title')?.textContent === 'Games');
    const active = await box.getAttribute('aria-activedescendant');
    assert.equal(await page.locator(`#${active} .shell-palette-title`).innerText(), 'Games');
    await until(page, () => true);
    await page.waitForTimeout(300);
    assert.ok(asked() > before, 'the page of the chosen result loads while the focus is in the field');
    await page.keyboard.press('ArrowDown');
    assert.notEqual(await box.getAttribute('aria-activedescendant'), active);
    await page.keyboard.press('ArrowUp');
    assert.equal(await box.getAttribute('aria-activedescendant'), active);
    await page.keyboard.press('Enter');
    await shows(page, 'games');
    await dialog.waitFor({ state: 'hidden' });
    assert.equal(await page.evaluate(() => location.hash), '#/games');
    await until(page, () => document.activeElement?.matches('cd-page-header h1') === true);

    // Escape: closed, the focus back where it was.
    await page.keyboard.press('Control+k');
    await dialog.waitFor();
    assert.deepEqual((await dialog.locator('[role="group"]').first().locator('.shell-palette-group').innerText()), 'Recent');
    await page.keyboard.press('Escape');
    await dialog.waitFor({ state: 'hidden' });
    assert.equal(await focused(page), 'h1[page-title]: Games');

    // A settings category, from the search button.
    await page.locator('cd-nav [data-part="search"]').click();
    await dialog.waitFor();
    await page.keyboard.type('appearance');
    await until(page, () => document.querySelector('[role="option"][aria-selected="true"] .shell-palette-title')?.textContent === 'Appearance');
    assert.equal(await page.locator('[role="option"][aria-selected="true"] .shell-palette-sub').innerText(), 'Settings');
    await page.keyboard.press('Enter');
    await shows(page, 'settings');
    assert.equal(await page.evaluate(() => location.hash), '#/settings/appearance');
    // Nothing found says so.
    await page.keyboard.press('Control+k');
    await dialog.waitFor();
    await page.keyboard.type('zzzqqq');
    await dialog.getByText('Nothing found for “zzzqqq”.').waitFor();
    assert.equal(await dialog.getByRole('option').count(), 0);
    await page.keyboard.press('Escape');

    // G, then a page's letter, outside text fields.
    await page.locator('cd-page-header h1').focus();
    await page.keyboard.press('g');
    await page.keyboard.press('c');
    await shows(page, 'cooling');
    assert.equal(await page.evaluate(() => location.hash), '#/cooling');
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('search: the best result comes first, alone, and Enter opens it; the groups follow in the order of their best hit', async () => {
    const { page, problems, context } = await site('#/home');
    await shows(page, 'home');
    const dialog = page.getByRole('dialog', { name: 'Search' });
    /** The groups and the chosen result for `text`. @param {string} text */
    const results = async (text) => {
      await page.keyboard.press('Control+k');
      await dialog.waitFor();
      await page.keyboard.press('Control+a');
      await page.keyboard.type(text);
      await page.waitForTimeout(400);
      return page.evaluate(() => ({
        groups: [...document.querySelectorAll('.shell-palette-group')].map((g) => g.textContent),
        best: [...document.querySelectorAll('.shell-palette-list [role="group"]')][0]?.querySelectorAll('[role="option"]').length,
        chosen: [...document.querySelectorAll('[role="option"][aria-selected="true"] :is(.shell-palette-title, .shell-palette-sub)')].map((x) => x.textContent).join(' · '),
      }));
    };
    // "update" is also a word of the on-screen display's page ("updates"): Settings' Updates still comes first.
    for (const [text, want] of [['update', 'Updates · Settings'], ['backup', 'Backups · Settings › General'], ['dark', 'Appearance · Settings'],
      ['cpu', 'CPU and memory load · Settings › This PC']]) {
      const r = await results(text);
      assert.deepEqual([r.groups[0], r.best, r.chosen], ['Best result', 1, want], `${text}: ${JSON.stringify(r)}`);
      await page.keyboard.press('Escape');
    }
    // Enter opens the best result.
    await results('update');
    await page.keyboard.press('Enter');
    await until(page, () => location.hash.startsWith('#/settings/updates'));
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('search opened while the service is still starting stays when the first page comes', async () => {
    /** @type {() => void} */
    let answer = () => {};
    const ready = new Promise((ok) => { answer = () => ok(undefined); });
    const { page, problems, context } = await h.page({ width: 1440, api: pretend({ '/api/status': async () => { await ready; return {}; } }) });
    await liveService(page);
    await page.goto(`${h.url}/#/settings`);
    await until(page, () => typeof (/** @type {any} */ (window).candelaHolds) === 'function');
    await page.keyboard.press('Control+K');
    await page.waitForSelector('dialog.shell-palette[open]');
    await page.keyboard.type('cool');
    answer();
    await shows(page, 'settings');
    assert.equal(await page.locator('dialog.shell-palette[open]').count(), 1);
    assert.equal(await page.locator('dialog.shell-palette input').inputValue(), 'cool');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('search: Ctrl+F opens it as Ctrl+K does, and the button shows it; pressed again it closes search and leaves the key to the browser’s find; with Shift, or in a text area, the browser’s', async () => {
    const { page, problems, context } = await site('#/devices');
    await shows(page, 'devices');
    const btn = page.locator('cd-nav [data-part="search"]');
    assert.equal(await btn.locator('.shell-search-keys').innerText(), 'Ctrl F');
    assert.equal(await btn.getAttribute('aria-keyshortcuts'), 'Control+F Control+K');
    // Whether the browser would act on the last Ctrl+F (find in the page): not prevented.
    await page.evaluate(() => window.addEventListener('keydown', (e) => {
      if (e.key.toLowerCase() === 'f' && e.ctrlKey) /** @type {any} */ (window).browserFind = !e.defaultPrevented;
    }));
    const browserFind = () => page.evaluate(() => /** @type {any} */ (window).browserFind);
    const dialog = page.getByRole('dialog', { name: 'Search' });
    await page.locator('cd-page-header h1').focus();
    await page.keyboard.press('Control+f');
    await dialog.waitFor();
    assert.equal(await browserFind(), false, 'search took it');
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('role')), 'combobox');
    // The keys' help says what the second press does.
    assert.match((await dialog.locator('.shell-palette-foot').innerText()).replace(/\s+/g, ' '), /Ctrl F to find in the page/);
    await page.keyboard.press('Control+f');
    await dialog.waitFor({ state: 'hidden' });
    assert.equal(await browserFind(), true, 'the second press is the browser’s');
    assert.equal(await focused(page), 'h1[page-title]: Devices', 'the focus back where it was');
    // Shift: the browser’s.
    await page.keyboard.press('Control+Shift+f');
    assert.equal(await browserFind(), true);
    assert.equal(await dialog.isVisible(), false);
    // Ctrl+K stays.
    await page.keyboard.press('Control+k');
    await dialog.waitFor();
    await page.keyboard.press('Escape');
    await dialog.waitFor({ state: 'hidden' });
    // In a text area the browser finds in the text.
    await page.evaluate(() => {
      const ta = document.createElement('textarea');
      ta.id = 'note';
      document.getElementById('main')?.append(ta);
    });
    await page.focus('#note');
    await page.keyboard.press('Control+f');
    assert.equal(await browserFind(), true);
    assert.equal(await dialog.isVisible(), false);
    // Search closed and something else focused at once (the close event comes a
    // task later): the focus stays there, not back on what had it before search.
    await page.keyboard.press('Control+k');
    await dialog.waitFor();
    await page.evaluate(() => {
      document.querySelector('cd-command-palette dialog')?.close();
      document.getElementById('note')?.focus();
    });
    await page.evaluate(() => new Promise((r) => setTimeout(r, 50)));
    assert.equal(await page.evaluate(() => document.activeElement?.id), 'note');
    await page.keyboard.press('Control+f');
    assert.equal(await browserFind(), true);
    assert.equal(await dialog.isVisible(), false);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Device capture in the navigation while its module is installed: last under System in the side nav, the slim rail and the More sheet (not the tab bar), current on its address instead of Modules, with its context menu; installed or removed, it comes and goes without a reload', async () => {
    const status = { this_pc: true, version: '0.1.19', optional_modules: ['capture'] };
    const { page, problems, context } = await site('#/devices', { width: 1440, more: { '/api/status': () => status } });
    await shows(page, 'devices');
    const item = page.locator('cd-nav a[data-page="capture"]');
    await item.waitFor();
    const system = () => page.evaluate(() => [...document.querySelectorAll('cd-nav .shell-nav-list[aria-labelledby="shell-nav-system"] a')].map((a) => a.getAttribute('data-page')));
    assert.deepEqual(await system(), ['performance', 'monitor', 'osd', 'capture']);
    assert.equal(await item.getAttribute('href'), '#/modules/extensions/capture');
    assert.equal(await item.locator('.shell-nav-label').innerText(), 'Device capture');
    assert.equal(await item.getAttribute('data-tip-keys'), null, 'no G shortcut');
    // Its page: its item is the current one, Modules isn't, and the header has no crumbs that would say Modules.
    await item.click();
    await shows(page, 'capture');
    assert.equal(await item.getAttribute('aria-current'), 'page');
    assert.equal(await page.locator('cd-nav a[data-page="modules"]').getAttribute('aria-current'), null);
    assert.equal(await page.locator('cd-page-header .shell-crumbs a').count(), 0);
    // Its context menu, as every item's.
    await item.click({ button: 'right' });
    const panel = page.locator('cd-context-menu [role="menu"]:popover-open');
    await panel.waitFor();
    assert.equal(await panel.getAttribute('aria-label'), 'Menu for Device capture');
    assert.deepEqual(await panel.locator('.kit-menu-item').allInnerTexts(), ['Open', 'Open in a new window']);
    await page.keyboard.press('Escape');
    // Search finds it once.
    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog', { name: 'Search' });
    await dialog.waitFor();
    await page.keyboard.type('device capture');
    await until(page, () => [...document.querySelectorAll('[role="option"] .shell-palette-title')].some((x) => x.textContent === 'Device capture'));
    assert.equal(await dialog.locator('[role="option"] .shell-palette-title', { hasText: /^Device capture$/ }).count(), 1);
    await page.keyboard.press('Escape');
    // Folded to the slim rail: still there, last of System.
    await page.locator('cd-nav [data-part="nav-fold"]').click();
    await until(page, () => document.querySelector('cd-app')?.getAttribute('data-nav') === 'slim');
    assert.deepEqual(await system(), ['performance', 'monitor', 'osd', 'capture']);
    // Removed on the Modules page (which asks for the status then; here the page is shown again, which does too): it goes at once; Modules is the current item again.
    const statusAgain = () => page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    delete (/** @type {any} */ (status)).optional_modules;
    await statusAgain();
    await item.waitFor({ state: 'detached' });
    assert.deepEqual(await system(), ['performance', 'monitor', 'osd']);
    assert.equal(await page.locator('cd-nav a[data-page="modules"]').getAttribute('aria-current'), 'page');
    // Installed again: back at once.
    status.optional_modules = ['capture'];
    await statusAgain();
    await item.waitFor();
    assert.equal(await item.getAttribute('aria-current'), 'page');
    await page.locator('cd-nav [data-part="nav-fold"]').click();
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Device capture on a phone: in the More sheet while installed, never in the tab bar; on another computer, or not installed, nowhere', async () => {
    /** @type {Record<string, any>} */
    const status = { this_pc: true, version: '0.1.19', optional_modules: ['capture'] };
    const { page, problems, context } = await site('#/devices', { width: 390, height: 844, touch: true, more: { '/api/status': () => status } });
    await shows(page, 'devices');
    const tabs = () => page.locator('cd-tab-bar .shell-tab[data-page]').evaluateAll((l) => l.map((a) => a.getAttribute('data-page')));
    const sheetPages = async () => {
      await page.locator('.shell-more-btn').click();
      const sheet = page.getByRole('dialog', { name: 'More pages' });
      await sheet.waitFor();
      const list = await sheet.locator('a[data-part="nav-item"]').evaluateAll((l) => l.map((a) => a.getAttribute('data-page')));
      await page.keyboard.press('Escape');
      await sheet.waitFor({ state: 'hidden' });
      return list;
    };
    await page.locator('.shell-more-btn').waitFor();
    assert.deepEqual(await tabs(), ['home', 'devices', 'lighting', 'cooling']);
    assert.deepEqual(await sheetPages(), ['audio', 'keyboard', 'performance', 'monitor', 'osd', 'capture', 'games', 'profiles', 'modules', 'settings']);
    // Another computer: its page could do nothing there, so no item.
    status.this_pc = false;
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await until(page, () => !document.querySelector('cd-nav a[data-page="capture"]'));
    assert.deepEqual(await sheetPages(), ['audio', 'keyboard', 'performance', 'monitor', 'osd', 'games', 'profiles', 'modules', 'settings']);
    // This PC again, the module not installed: nowhere either.
    status.this_pc = true;
    status.optional_modules = [];
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await page.waitForTimeout(300);
    assert.deepEqual(await sheetPages(), ['audio', 'keyboard', 'performance', 'monitor', 'osd', 'games', 'profiles', 'modules', 'settings']);
    assert.deepEqual(await tabs(), ['home', 'devices', 'lighting', 'cooling']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('context menus in the navigation: a page’s item opens it here or in a new window; the Now row’s has the lights and the profiles; the phone’s tabs have the same; the chrome shows none', async () => {
    const { page, problems, context } = await site('#/devices');
    await shows(page, 'devices');
    await page.waitForSelector('cd-nav a[data-page="cooling"][data-actions]');
    const menu = () => page.evaluate(() => {
      const panel = document.querySelector('cd-context-menu [role="menu"]:popover-open');
      return panel ? { name: panel.getAttribute('aria-label'), items: [...panel.querySelectorAll('.kit-menu-item')].map((el) => el.textContent?.trim()) } : null;
    });
    const closed = () => until(page, () => !document.querySelector('cd-context-menu [role="menu"]:popover-open'));
    await page.click('cd-nav a[data-page="cooling"]', { button: 'right' });
    await until(page, () => !!document.querySelector('cd-context-menu [role="menu"]:popover-open'));
    assert.deepEqual(await menu(), { name: 'Menu for Cooling', items: ['Open', 'Open in a new window'] });
    // In a new window.
    const [popup] = await Promise.all([context.waitForEvent('page'), page.click('cd-context-menu .kit-menu-item:has-text("Open in a new window")')]);
    await popup.waitForLoadState();
    assert.match(popup.url(), /#\/cooling$/);
    await popup.close();
    await closed();
    assert.equal(await page.evaluate(() => location.hash), '#/devices', 'this window stays');
    // Here, from the keyboard.
    await page.focus('cd-nav a[data-page="audio"]');
    await page.keyboard.press('Shift+F10');
    await until(page, () => !!document.querySelector('cd-context-menu [role="menu"]:popover-open'));
    assert.equal((await menu())?.name, 'Menu for Audio');
    await page.keyboard.press('Enter');
    await until(page, () => location.hash === '#/audio');

    // The Now row: the lights off.
    await page.click('cd-nav .shell-now-row', { button: 'right', position: { x: 4, y: 4 } });
    await until(page, () => !!document.querySelector('cd-context-menu [role="menu"]:popover-open'));
    assert.deepEqual(await menu(), { name: 'Menu for Now', items: ['Open', 'Turn all lighting off (brightness 0)', 'All profiles'] });
    await page.keyboard.press('Escape');
    await closed();

    // The search button and the nav's empty space: no menu, and not the browser's.
    await page.evaluate(() => window.addEventListener('contextmenu', (e) => { /** @type {any} */ (window).browserMenu = !e.defaultPrevented; }));
    for (const sel of ['cd-nav [data-part="search"]', 'cd-nav .shell-nav-end']) {
      await page.click(sel, { button: 'right', position: { x: 2, y: 2 } });
      assert.equal(await page.evaluate(() => /** @type {any} */ (window).browserMenu), false, sel);
      assert.equal(await menu(), null, sel);
    }
    await context.close();

    // A phone’s tab.
    const phone = await site('#/devices', { width: 390, height: 800, touch: true });
    await shows(phone.page, 'devices');
    await phone.page.waitForSelector('cd-tab-bar a[data-page="lighting"][data-actions]');
    await phone.page.locator('cd-tab-bar a[data-page="lighting"]').dispatchEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 100, clientY: 770 });
    await until(phone.page, () => document.querySelector('cd-context-menu [role="menu"]:popover-open')?.getAttribute('aria-label') === 'Menu for Lighting');
    assert.deepEqual(real(problems), []);
    assert.deepEqual(real(phone.problems), []);
    await phone.context.close();
  });

  test('search: a page’s provider is searched instead of the shell’s with its id, whichever loads first; its item opens its address and brings a row into view', async () => {
    const { page, problems, context } = await site('#/settings/general');
    await shows(page, 'settings');
    // A page's own provider with the id of one of the shell's (Settings'):
    // here before search first opens, and so before the shell's own providers
    // have loaded (with the palette).
    const register = () => page.evaluate(async () => {
      const main = /** @type {HTMLScriptElement} */ (document.querySelector('script[src$="main.js"]')).src;
      const { registerSearchProvider } = await import(new URL('./shell/search.js', main).href);
      /** @type {any} */ (window).removeRows = registerSearchProvider({
        id: 'settings',
        group: 'settings',
        items: [{ title: 'Frame rate', sub: 'Settings › This PC', keywords: ['fps'], href: '#/settings/pc', reveal: 'test-row' }],
      });
    });
    await register();
    const dialog = page.getByRole('dialog', { name: 'Search' });
    const chosen = (/** @type {string} */ text) => until(page, (t) => document.querySelector('[role="option"][aria-selected="true"] .shell-palette-title')?.textContent === t, text);
    /** Searches for `text`: what is found first, or null. @param {string} text */
    const search = async (text) => {
      await page.keyboard.press('Control+k');
      await dialog.waitFor();
      await page.keyboard.type(text);
      await page.waitForTimeout(150);
      const first = await page.evaluate(() => document.querySelector('[role="option"][aria-selected="true"] .shell-palette-title')?.textContent ?? null);
      return first;
    };
    // The shell's Settings provider isn't searched; the page's is.
    assert.equal(await search('expert'), null);
    await page.keyboard.press('Escape');
    assert.equal(await search('frame rate'), 'Frame rate');
    await page.keyboard.press('Enter');
    await until(page, () => location.hash === '#/settings/pc');
    await shows(page, 'settings');
    // The row the item names is brought into view and flashed once the page shows it.
    await page.evaluate(() => {
      const row = document.createElement('p');
      row.id = 'test-row';
      row.textContent = 'Frame rate';
      document.querySelector('#main > .page:not([hidden])')?.append(row);
    });
    await until(page, () => document.getElementById('test-row')?.classList.contains('shell-flash') === true);
    // Without it, the shell's again; with it again (the shell's now loaded first), the page's.
    await page.evaluate(() => /** @type {any} */ (window).removeRows());
    await search('expert');
    await chosen('Expert');
    await page.keyboard.press('Escape');
    await register();
    assert.equal(await search('expert'), null);
    await page.keyboard.press('Escape');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('banners: an update, an alert, a countdown and the service not answering, each told as its tone says; the toasts have a landmark', async () => {
    const status = {
      this_pc: true, version: '0.1.19',
      alerts: {
        active: [{ id: 'a1', name: 'Coolant too warm', notify: true, text: 'Coolant at 41.2 °C', when: 'warn' }, { id: 'a2', name: 'Pump stops', notify: true, when: 'warn' }],
        countdown: { id: 'a2', name: 'Pump stops', action: 'shutdown', left_s: 90 },
      },
    };
    const { page, problems, context, live } = await site('#/devices', {
      more: {
        '/api/status': () => status,
        '/api/update': { available: { version: '0.1.20' }, state: 'idle', package: {} },
      },
    });
    await shows(page, 'devices');
    const region = page.getByRole('region', { name: 'Messages' });
    await region.locator('cd-banner').nth(2).waitFor();
    const list = () => region.locator('cd-banner').evaluateAll((l) => l.map((b) => `${b.getAttribute('tone')} ${b.getAttribute('role')}: ${b.querySelector('.kit-banner-heading')?.textContent?.trim()}`));
    assert.deepEqual(await list(), [
      'bad alert: The PC shuts down in 1:30: Pump stops.',
      'warn status: Alert: Coolant too warm.',
      'info status: Candela 0.1.20 is available.',
    ]);
    // The navigation says so too: Monitor's count, Settings' dot, in their names.
    assert.equal(await page.locator('cd-nav a[data-page="monitor"] .shell-count').innerText(), '2');
    await page.getByRole('link', { name: 'Monitor, 2 alerts on', exact: true }).waitFor();
    await page.getByRole('link', { name: 'Settings, Version 0.1.20 is available', exact: true }).waitFor();
    // Dismissed: gone, also after the next status.
    await region.locator('cd-banner[tone="info"]').getByRole('button', { name: 'Dismiss' }).click();
    await until(page, () => !document.querySelector('cd-banners cd-banner[tone="info"]'));
    // The alerts end (the live status says so first): their banners go.
    status.alerts = { active: [] };
    live.send({ type: 'status', alerts: status.alerts });
    await until(page, () => !document.querySelector('cd-banners cd-banner'));
    assert.equal(await region.isVisible(), false, 'no banners: the region takes no room');
    assert.equal(await page.locator('cd-nav a[data-page="monitor"] .shell-count').count(), 0);

    // The service stops answering: after a moment, the banner says so (politely).
    live.refuse(true);
    await page.waitForSelector('cd-banners cd-banner[tone="warn"]', { timeout: 8000 });
    assert.deepEqual(await list(), ['warn status: Candela isn’t answering.']);
    assert.equal(await page.locator('cd-nav .shell-now-sum-sub').innerText(), 'Service not answering', 'the Now row says so');
    live.refuse(false);
    await page.waitForFunction(() => !document.querySelector('cd-banners cd-banner'), null, { timeout: 15000 });

    assert.equal(await page.getByRole('region', { name: 'Notifications' }).getAttribute('id'), 'toasts');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the safety banner: over everything, an open modal dialog included, and the page moves down by its height', async () => {
    const { page, problems, context, live } = await site('#/devices');
    await shows(page, 'devices');
    const dialog = page.getByRole('dialog', { name: 'Search' });
    await page.keyboard.press('Control+k');
    await dialog.waitFor();
    // It comes while the search is open.
    live.send({ type: 'status', fans: [{ device: 'cp', channel: 'fan1', rpm: 2900, duty: 100, state: 'critical' }] });
    const banner = page.locator('[data-part="safety"]');
    await banner.waitFor();
    assert.equal(await banner.getAttribute('role'), 'alert');
    assert.match(await banner.innerText(), /Overheating\.[\s\S]*Every fan and pump Candela controls runs at full speed/);
    const r = await page.evaluate(() => {
      const box = /** @type {HTMLElement} */ (document.querySelector('[data-part="safety"]')).getBoundingClientRect();
      return { top: box.top, h: Math.ceil(box.height) };
    });
    assert.equal(r.top, 0);
    // The room follows the banner's size (a ResizeObserver: a frame later).
    await until(page, (h) => getComputedStyle(document.documentElement).getPropertyValue('--shell-safety-h') === `${h}px`, r.h);
    assert.equal(await page.evaluate(() => getComputedStyle(/** @type {HTMLElement} */ (document.querySelector('cd-app'))).paddingTop), `${r.h}px`,
      'the shell moved down by its height');
    // Over the dialog's backdrop: the banner looks the same with the search open
    // and closed. (The modal dialog makes the rest of the page inert, the banner
    // too, so only what is drawn can tell.)
    const clip = { x: 0, y: 0, width: 640, height: r.h };
    const withSearch = await page.screenshot({ clip });
    await page.keyboard.press('Escape');
    await dialog.waitFor({ state: 'hidden' });
    const alone = await page.screenshot({ clip });
    assert.ok(withSearch.equals(alone), 'the search’s backdrop doesn’t cover it');
    // A dialog opened after it: the banner is shown again, over it.
    await page.keyboard.press('Control+k');
    await dialog.waitFor();
    await page.waitForTimeout(100);
    assert.ok((await page.screenshot({ clip })).equals(alone), 'nor does a dialog opened after it');
    await page.keyboard.press('Escape');
    // Cool again: gone, and the room with it.
    live.send({ type: 'status', fans: [{ device: 'cp', channel: 'fan1', rpm: 900, duty: 40, state: 'ok' }] });
    await banner.waitFor({ state: 'detached' });
    assert.equal(await page.evaluate(() => getComputedStyle(/** @type {HTMLElement} */ (document.querySelector('cd-app'))).paddingTop), '0px');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('search finds every setting (Settings’ index, loaded with the palette): its tab’s name under it; Enter opens the tab, and Settings brings the row into view, marks it and gives it the focus', async () => {
    const { page, problems, context } = await site('#/devices', { more: { '/api/settings': { fps: 60, brightness: 1, demo: false } } });
    await shows(page, 'devices');
    const index = () => h.requests.filter((r) => r.path === '/js/pages/settings/search-index.js').length;
    const before = index();
    await page.waitForTimeout(300);
    assert.equal(index(), before, 'the start loads no page, nor its index');
    await page.locator('cd-page-header h1').focus();
    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog', { name: 'Search' });
    await dialog.waitFor();
    await page.keyboard.type('frame rate');
    await until(page, () => document.querySelector('[role="option"][aria-selected="true"] .shell-palette-title')?.textContent === 'Frame rate');
    assert.equal(await page.locator('[role="option"][aria-selected="true"] .shell-palette-sub').innerText(), 'Settings › This PC');
    assert.ok(index() > before, 'the index loads with the palette');
    await page.keyboard.press('Enter');
    await shows(page, 'settings');
    await until(page, () => location.hash === '#/settings/pc/fps');
    await until(page, () => !!document.activeElement?.closest('#setting-fps') && document.querySelector('#setting-fps')?.hasAttribute('highlight') === true);
    // A setting of another tab, from Settings itself.
    await page.keyboard.press('Control+k');
    await dialog.waitFor();
    await page.keyboard.type('website address');
    await until(page, () => document.querySelector('[role="option"][aria-selected="true"] .shell-palette-title')?.textContent === 'Website address');
    assert.equal(await page.locator('[role="option"][aria-selected="true"] .shell-palette-sub').innerText(), 'Settings › Connections');
    await page.keyboard.press('Enter');
    await until(page, () => location.hash === '#/settings/connections/bind');
    await until(page, () => !!document.activeElement?.closest('#setting-bind'));
    // The header keeps Settings; the tab is marked in it.
    assert.equal(await page.locator('cd-page-header [data-part="page-title"]').innerText(), 'Settings');
    assert.equal(await page.locator('cd-page-header cd-tabs [aria-current="page"]').innerText(), 'Connections');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('an older page’s own page (a game’s): its name and state in the heading, the page above as a breadcrumb; on a phone the state under a top bar of its own height', async () => {
    const more = { '/api/games/catalog': { games: [{ id: 'barotrauma', name: 'Barotrauma', source: 'adapter', installed: true, enabled: false, icon: null, cover: null, hero: null, logo: null }] } };
    for (const width of [1280, 390]) {
      const { page, problems, context } = await site('#/games/barotrauma', { width, height: 800, more });
      await shows(page, 'games');
      await until(page, () => /Barotrauma/.test(document.querySelector('cd-page-header [data-part="page-title"]')?.textContent ?? ''));
      assert.equal((await title(page)).replace(/\s+/g, ' ').trim(), 'Barotrauma Off', `${width} px`);
      if (width === 1280) {
        assert.deepEqual(await page.locator('cd-page-header [data-part="breadcrumbs"] a').evaluateAll((l) => l.map((a) => a.textContent)), ['Games']);
      } else {
        // A short page: the top bar keeps its height; the state shows right under it.
        const box = await page.evaluate(() => ({
          bar: document.querySelector('cd-top-bar')?.getBoundingClientRect().height,
          inner: document.querySelector('cd-top-bar .shell-top-bar')?.getBoundingClientRect().height,
          state: document.querySelector('cd-page-header .shell-title-status')?.getBoundingClientRect().height,
        }));
        assert.ok(box.bar !== undefined && box.inner !== undefined && box.bar - box.inner <= 1, `the top bar is ${box.bar} px, its bar ${box.inner}`);
        assert.ok((box.state ?? 0) > 0, 'the state shows');
      }
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });

  test('old addresses: a Windows notification’s #/sensors/alerts opens Monitor’s alerts', async () => {
    const { page, problems, context } = await site('#/sensors/alerts');
    await shows(page, 'monitor');
    await until(page, () => location.hash === '#/monitor/alerts');
    assert.equal(await title(page), 'Monitor');
    // The alerts open in a sheet over the page.
    await page.waitForSelector('cd-sheet[open] cd-sensor-alerts');
    assert.equal(await page.title(), 'Alerts – Monitor – Candela');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the keyboard: the skip link, then the shell and the page in order; every control named; the focus always shows', async () => {
    const { page, problems, context } = await site('#/devices');
    await shows(page, 'devices');
    await page.keyboard.press('Tab');
    assert.equal(await focused(page), 'a: Skip to content');
    await page.keyboard.press('Enter');
    assert.equal(await focused(page), 'h1[page-title]: Devices', 'the skip link goes to the page’s title');
    // From the top again: the brand, search, the eleven pages, the Now row (the
    // block's opener, then the lights), Modules, Settings and the fold button.
    await page.reload();
    await shows(page, 'devices');
    /**
     * Whether the focused element shows a ring. A slider shows it on its thumb,
     * which styles can't be read from: its picture with the focus must differ
     * from the one without.
     * @param {Buffer | null} alone @param {any} box
     */
    const ringShows = async (alone, box) => {
      const ring = await page.evaluate(() => {
        const a = /** @type {HTMLElement} */ (document.activeElement);
        if (a.matches('input[type="range"]')) return null;
        const s = getComputedStyle(a);
        return (s.outlineStyle !== 'none' && parseFloat(s.outlineWidth) > 0) || s.boxShadow !== 'none';
      });
      return ring ?? (!!alone && !(await page.screenshot({ clip: box })).equals(alone));
    };
    /** @type {string[]} */
    const order = [];
    /** @type {string[]} */
    const unseen = [];
    for (let i = 0; i < 40; i++) {
      await page.keyboard.press('Tab');
      const now = await focused(page);
      // Past the page's last control, out of the document.
      if (now.startsWith('body')) break;
      order.push(now);
      if (!(await ringShows(null, null))) unseen.push(order.at(-1) ?? '');
    }
    assert.deepEqual(order.slice(1, 14), [
      'a: Candela, Home', 'button[search]: Search pages, devices, settings and actions',
      ...PAGES.map((n) => `a[nav-item]: ${n}`),
    ]);
    assert.match(order[14], /^button: Now: Default, /, 'then the Now row');
    assert.equal(order[15], 'button: Lights', 'its lights button');
    assert.deepEqual(order.slice(16, 19), ['a[nav-item]: Modules', 'a[nav-item]: Settings', 'button[nav-fold]: Collapse the sidebar']);
    assert.deepEqual(unseen.filter((x) => !/^(a: Skip to content)$/.test(x)), [], 'each shows where the focus is');

    // The Now block, opened from its row: the focus goes in, and on through the
    // profile, quick lighting, the lights, the brightness and the connection.
    await page.locator('cd-nav .shell-now-sum').focus();
    await page.keyboard.press('Enter');
    await until(page, () => document.querySelector('#shell-now')?.matches(':popover-open'));
    await until(page, () => !!document.activeElement?.closest('#shell-now'));
    const slider = page.locator('#shell-now input[type="range"]');
    const sliderBox = await slider.evaluate((e) => { const r = e.getBoundingClientRect(); return { x: r.left - 6, y: r.top - 6, width: r.width + 12, height: r.height + 12 }; });
    const sliderAlone = await page.screenshot({ clip: sliderBox });
    /** @type {string[]} */
    const inside = [];
    for (let i = 0; i < 30 && await page.evaluate(() => !!document.activeElement?.closest('#shell-now')); i++) {
      inside.push(await focused(page));
      if (!(await ringShows(sliderAlone, sliderBox))) unseen.push(inside.at(-1) ?? '');
      await page.keyboard.press('Tab');
    }
    assert.match(inside[0], /^select: /, 'the profile first');
    assert.equal(inside[1], 'button: Default’s own lighting', 'quick lighting');
    assert.ok(inside.some((o) => o.startsWith('input')), inside.join(' | '));
    assert.ok(inside.at(-1)?.startsWith('a: Service running'), inside.join(' | '));
    assert.deepEqual(unseen.filter((x) => !/^(a: Skip to content)$/.test(x)), [], 'each in the block shows the focus too');
    await page.keyboard.press('Escape');
    for (const [width, layout] of /** @type {const} */ ([[1280, 'side'], [900, 'rail'], [390, 'phone']])) {
      await page.setViewportSize({ width, height: 900 });
      await until(page, (l) => document.querySelector('cd-app')?.getAttribute('data-layout') === l, layout);
      assert.deepEqual(await unnamedControls(page), [], `${width} px`);
    }
    assert.deepEqual(real(problems), []);
    await context.close();
  });
  test('the window’s shortcuts: “?” lists them, those of the page on show first; not while typing; the way from there to the hotkeys', async () => {
    const { page, problems, context } = await site('#/cooling');
    await shows(page, 'cooling');
    const dialog = page.getByRole('dialog', { name: 'Shortcuts in this window' });
    /** The list's groups, in order. */
    const groups = () => dialog.locator('cd-section').evaluateAll((all) => all.map((s) => s.getAttribute('heading')));
    // A German keyboard, as the browser tells: the keys meant by their place say what stands on them.
    await page.evaluate(() => Object.defineProperty(navigator, 'keyboard', {
      configurable: true,
      value: { getLayoutMap: async () => new Map([['BracketLeft', 'ü'], ['BracketRight', '+'], ['KeyA', 'a']]) },
    }));
    await page.keyboard.press('?');
    await dialog.waitFor();
    assert.deepEqual((await groups()).slice(0, 4), ['On every page', 'Open a page', 'In search', 'On a point of a curve']);
    // Each key as it stands on the keyboard, two pressed one after the other included.
    const lines = await dialog.locator('.shell-shortcut').evaluateAll((all) => all.map((row) => `${[...row.querySelectorAll('cd-keys')]
      .map((k) => [...k.querySelectorAll('kbd')].map((x) => x.textContent).join('+')).join(' ')}: ${row.querySelector('dd')?.textContent}`));
    assert.ok(lines.includes('Ctrl+K Ctrl+F: Search'), lines.join(' | '));
    assert.ok(lines.includes('+ −: Zoom in and out'), lines.join(' | '));
    assert.ok(lines.includes('Ü: The device before') && lines.includes('+: The device after'), lines.join(' | '));
    assert.ok(lines.includes('Ü +: Turn it by 15°, with Shift by 1°'), lines.join(' | '));
    // Every key a handler of the window listens for has its line; the rescue key comes first.
    assert.equal(lines.find((l) => !/^G /.test(l)), 'Ctrl+Alt+Shift+R: Back to Candela’s own look, if a theme can’t be read');
    for (const line of ['Shift+F10 Menu: The menu of what has the focus', 'Esc: Close a dialog, a menu or search', 'Enter: Open the chosen result',
      'Ctrl+Enter: Open it in a new window', 'Ctrl+C: Copy a reading’s value', 'Ctrl+Shift+Z Ctrl+Y: Redo', '+: Add a point', 'Del −: Remove the point', 'G: Show it in a graph']) {
      assert.ok(lines.includes(line), `${line}: ${lines.join(' | ')}`);
    }
    // A field finds them.
    const find = dialog.getByRole('searchbox', { name: 'Find a shortcut' });
    await find.fill('graph');
    await until(page, () => [...document.querySelectorAll('.shell-shortcuts .shell-shortcut')].filter((r) => !(/** @type {HTMLElement} */ (r)).closest('[hidden]')).length === 1);
    await find.fill('xyzzy');
    await dialog.getByText('No shortcut matches').waitFor();
    await find.fill('');
    await dialog.getByRole('button', { name: 'Close', exact: true }).last().focus();
    // Every key has its cap: no page without a letter of its own is listed.
    assert.deepEqual(lines.filter((l) => /^(G )?:/.test(l)), []);
    assert.ok(lines.includes('G K: Keybinds'), lines.join(' | '));
    assert.ok(lines.includes('← → ↑ ↓: Move the point, with Shift in bigger steps'), lines.join(' | '));
    assert.equal(await page.evaluate(() => document.activeElement?.textContent?.trim()), 'Close');
    assert.deepEqual(await unnamedControls(page), []);
    await page.keyboard.press('Escape');
    await dialog.waitFor({ state: 'detached' });
    // In a text field it is a question mark.
    await page.keyboard.press('Control+k');
    await page.getByRole('combobox', { name: 'Search' }).pressSequentially('?');
    assert.equal(await dialog.count(), 0);
    await page.keyboard.press('Escape');
    await until(page, () => !document.querySelector('dialog[open]') && !document.activeElement?.closest('dialog'));
    // Keys that work from any program are the Keybinds page's.
    await page.keyboard.press('?');
    await dialog.getByRole('link', { name: 'Hotkeys for other programs' }).click();
    await shows(page, 'keyboard');
    await dialog.waitFor({ state: 'detached' });
    await page.evaluate(() => { location.hash = '#/home'; });
    await shows(page, 'home');
    await page.keyboard.press('g');
    await page.keyboard.press('k');
    await shows(page, 'keyboard');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('signed in on this PC: the page sends its key with what it asks; one signed in before keys gets one by itself and goes on', async () => {
    const KEY = `${'0'.repeat(24)}.${'a'.repeat(64)}`;
    const full = pretend()['/api/status'];
    /** @type {string[]} */
    const keys = [];
    let traded = false;
    const p = await h.page({ api: pretend({
      '/api/status': (/** @type {any} */ r) => { keys.push(r.request.headers()['x-candela-key'] ?? ''); return traded ? full : { version: '0.1.19', instance: 'x', uptime_s: 5, signed_in: false }; },
      '/api/devices': (/** @type {any} */ r) => (r.request.headers()['x-candela-key'] === KEY ? [] : reply(401, { error: 'not signed in', local: true })),
      'POST /api/local/key': () => { traded = true; return { key: KEY }; },
    }) });
    await liveService(p.page);
    await p.page.goto(`${h.url}/#/devices`);
    await p.page.waitForFunction(() => localStorage.getItem('candela.pageKey'), undefined, { timeout: 8000 });
    await shows(p.page, 'devices');
    assert.equal(keys[0], '', 'none before it had one');
    assert.equal(keys.at(-1), KEY);
    assert.equal(await p.page.locator('.signin-page').count(), 0);
    assert.deepEqual(real(p.problems).filter((x) => !/status of 401/.test(x)), []);
    await p.context.close();
  });

  test('not signed in on this PC: one page saying how to sign in over the website; it goes on by itself once the browser is signed in', async () => {
    let signedIn = false;
    const full = pretend()['/api/status'];
    const { page, problems, context } = await site('#/devices', {
      more: {
        '/api/status': () => (signedIn ? full : { version: '0.1.19', instance: 'x', uptime_s: 5, signed_in: false }),
        '/api/devices': () => (signedIn ? [] : reply(401, { error: 'not signed in', local: true })),
      },
    });
    const box = page.locator('.signin-page[role="alert"]');
    await box.waitFor({ timeout: 8000 });
    assert.equal(await box.locator('h1').innerText(), 'This browser isn’t signed in to Candela on this PC');
    assert.match(await box.innerText(), /candela open/);
    assert.equal(await page.locator('.signin-page').count(), 1, 'one page, however many requests were refused');
    signedIn = true;
    await page.waitForFunction(() => !document.querySelector('.signin-page'), undefined, { timeout: 8000 });
    await shows(page, 'devices');
    assert.deepEqual(real(problems).filter((p) => !/status of 401/.test(p)), []);
    await context.close();
  });

  test('Back and Forward: the page comes back scrolled where it was, the focus on the same control; a new address starts at the top', async () => {
    for (const [width, height] of [[1280, 450], [390, 600]]) {
      const { page, problems, context } = await site('#/settings/appearance', { width, height });
      await shows(page, 'settings');
      await page.waitForFunction(() => document.documentElement.scrollHeight > innerHeight + 450, undefined, { timeout: 8000 });
      // While one scrolls the place is written a few times a second at most.
      await page.evaluate(() => {
        const was = history.replaceState.bind(history);
        /** @type {any} */ (window).writes = 0;
        history.replaceState = (...a) => { /** @type {any} */ (window).writes++; return was(...a); };
      });
      const took = await page.evaluate(async () => {
        const t0 = performance.now();
        let gaps = 0;
        let last = t0;
        for (let y = 0; y <= 400; y += 5) {
          scrollTo(0, y);
          await new Promise((ok) => requestAnimationFrame(ok));
          const now = performance.now();
          gaps = Math.max(gaps, now - last);
          last = now;
        }
        return { ms: performance.now() - t0, gaps };
      });
      const writes = await page.evaluate(() => /** @type {any} */ (window).writes);
      assert.ok(writes <= Math.ceil(took.ms / 250) + 1, `${writes} writes in ${Math.round(took.ms)} ms`);
      assert.ok(took.gaps < 400, `a frame took ${Math.round(took.gaps)} ms while scrolling`);
      // A control below the fold has the focus.
      const name = await page.evaluate(() => {
        const all = [...document.querySelectorAll('#main a[href], #main button, #main input')].map((el) => /** @type {HTMLElement} */ (el));
        const el = all.find((x) => { const r = x.getBoundingClientRect(); return r.top > 100 && r.bottom < innerHeight - 20 && r.width > 0; });
        el?.focus({ preventScroll: true });
        return el ? el.outerHTML.slice(0, 120) : '';
      });
      assert.ok(name, 'a control in view');
      await page.waitForTimeout(400);
      assert.equal(await page.evaluate(() => location.hash), '#/settings/appearance', 'the address stays');
      const y = await page.evaluate(() => scrollY);
      await page.evaluate(() => { location.hash = '#/devices'; });
      await shows(page, 'devices');
      assert.equal(await page.evaluate(() => scrollY), 0, 'a new address starts at the top');
      await page.goBack();
      await shows(page, 'settings');
      await page.waitForFunction((at) => Math.abs(scrollY - at) < 2, y, { timeout: 3000 });
      assert.equal(await page.evaluate(() => document.activeElement?.outerHTML.slice(0, 120)), name, 'the same control has the focus');
      // A reload keeps the place too.
      await page.reload();
      await shows(page, 'settings');
      await page.waitForFunction((at) => Math.abs(scrollY - at) < 2, y, { timeout: 3000 });
      await page.goForward();
      await shows(page, 'devices');
      assert.equal(await page.evaluate(() => scrollY), 0);
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });
});
