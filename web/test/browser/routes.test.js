// Every route of the website opens, as the app loads it (js/main.js, the whole
// shell), without a console error, an uncaught error, a policy violation or a file
// of the website that fails to load: as a link opened in a new window, and one
// after the other in the same window. Old addresses go where they went before.
//
// The pretend service answers the status, the appearance and the lists every page
// asks for first; anything else gets a 404, as from an older service, which the
// website falls back from. The 404s of those API calls, and the live connection
// the pretend service doesn't have, are the only errors forgiven.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';
import { pretend, real, shows } from './site-service.js';

const skip = await skipReason();

/**
 * The headings on show that skip a level after the one before them ("h1 → h3: Cooling"):
 * a screen reader jumps by headings, and a missing level sounds like missing content.
 * @param {import('playwright-core').Page} page
 */
const skippedLevels = (page) => page.evaluate(() => {
  const shown = [...document.querySelectorAll('h1, h2, h3, h4, h5, h6')].filter((h) => !!(/** @type {HTMLElement} */ (h).offsetParent) || h.getClientRects().length > 0);
  /** @type {string[]} */
  const out = [];
  let before = 0;
  for (const h of shown) {
    const level = Number(h.tagName[1]);
    if (before && level > before + 1) out.push(`h${before} → h${level}: ${h.textContent?.replace(/\s+/g, ' ').trim()}`);
    before = level;
  }
  return out;
});

/**
 * Each route: the address, the router's name of the page it shows, and the
 * address it becomes when it moved (redirects).
 * @type {[string, string, string?][]}
 */
const ROUTES = [
  ['', 'home'],
  ['#/home', 'home'],
  ['#/devices', 'devices'],
  ['#/devices/virtual%3Ahub', 'devices'],
  ['#/devices/group:memory', 'devices'],
  ['#/lighting', 'lighting'],
  ['#/lighting/layout', 'lighting'],
  ['#/cooling', 'cooling'],
  ['#/performance', 'performance'],
  ['#/osd', 'osd'],
  ['#/monitor', 'monitor'],
  ['#/monitor/calculated', 'monitor'],
  ['#/monitor/alerts', 'monitor'],
  ['#/audio', 'audio'],
  ['#/audio/profiles', 'audio'],
  ['#/audio/lighting', 'audio'],
  // The Audio page's old tabs: Outputs and Inputs open the default device of
  // their kind once one is listed (none here: the overview), Mixes, the Mixer
  // and Devices alone are the overview.
  ['#/audio/outputs', 'audio', '#/audio'],
  ['#/audio/inputs', 'audio', '#/audio'],
  ['#/audio/mixes', 'audio', '#/audio'],
  ['#/audio/mixer', 'audio', '#/audio'],
  ['#/audio/devices', 'audio', '#/audio'],
  ['#/audio/lighting/sound-sources', 'audio'],
  ['#/games', 'games'],
  ['#/games/cyberpunk', 'games'],
  ['#/keyboard', 'keyboard'],
  ['#/keyboard/keys', 'keyboard'],
  ['#/keyboard/layouts', 'keyboard'],
  ['#/keyboard/games', 'keyboard'],
  ['#/keyboard/games/elite', 'keyboard'],
  ['#/profiles', 'profiles'],
  ['#/profiles/Default', 'profiles'],
  ['#/modules', 'modules'],
  ['#/modules/library', 'modules', '#/modules'],
  ['#/modules/extensions/capture', 'capture'],
  ['#/modules/micfx', 'modules'],
  ['#/settings', 'settings'],
  ...['general', 'appearance', 'pc', 'connections', 'expert', 'about']
    .map((m) => /** @type {[string, string]} */ ([`#/settings/${m}`, 'settings'])),
  ['#/kit', 'kit'],
  // Addresses that moved (docs/develop/website-frame.md, "How pages load"), and older ones.
  ['#/fans', 'cooling', '#/cooling'],
  ['#/sensors', 'monitor', '#/monitor'],
  ['#/sensors/alerts', 'monitor', '#/monitor/alerts'],
  ['#/sensors/calculated', 'monitor', '#/monitor/calculated'],
  ['#/performance/osd', 'osd', '#/osd'],
  // Screens are in Devices now, the on-screen display a page of its own.
  ['#/screens/osd', 'osd', '#/osd'],
  ['#/screens', 'devices', '#/devices'],
  ['#/screens/virtual_lcd%3Aaio', 'devices', '#/devices/virtual_lcd%3Aaio'],
  ['#/performance/gpu', 'performance', '#/performance'],
  ['#/lighting/effects', 'lighting', '#/lighting'],
  ['#/capture', 'capture', '#/modules/extensions/capture'],
  // The Modules page's tabs and their filters: one page now.
  ...['devices', 'devices/installed', 'extensions', 'extensions/found', 'sub-modules', 'sub-modules/installable', 'installed', 'installable', 'found', 'features', 'features/found']
    .map((m) => /** @type {[string, string, string]} */ ([`#/modules/${m}`, 'modules', '#/modules'])),
  ['#/modules/features/capture', 'capture', '#/modules/extensions/capture'],
  ['#/lcds', 'devices', '#/devices'],
  // Settings' ten categories until 2026-12-22, and those before them; every row's
  // address is checked in settings.test.js.
  ['#/settings/system', 'settings', '#/settings/general/autostart'],
  ['#/settings/devices', 'settings', '#/settings/pc/hid'],
  ['#/settings/lighting', 'settings', '#/settings/pc/profile-fade'],
  ['#/settings/sensors', 'settings', '#/settings/pc/sensor-sources'],
  ['#/settings/quick', 'settings', '#/settings/connections/stream-deck'],
  ['#/settings/home-assistant', 'settings', '#/settings/connections/mqtt'],
  ['#/settings/developer', 'settings', '#/settings/expert'],
  ['#/settings/updates', 'settings', '#/settings/updates'],
  // Rows on other pages now.
  ['#/settings/quick/hotkeys', 'keyboard', '#/keyboard'],
  ['#/settings/connections/hotkeys', 'keyboard', '#/keyboard'],
  ['#/settings/devices/experimental', 'modules', '#/modules/experimental'],
  ['#/settings/lighting/profile-files', 'profiles', '#/profiles'],
  ['#/settings/sensors/graphics-cards', 'monitor', '#/monitor/cards'],
  ['#/settings/screen', 'settings', '#/settings/pc/capture'],
  ['#/settings/ambience', 'settings', '#/settings/pc/capture'],
  ['#/settings/ambience/capture-fps', 'settings', '#/settings/pc/capture-fps'],
  ['#/settings/games', 'settings', '#/settings/expert/adapters'],
  ['#/settings/games/adapters', 'settings', '#/settings/expert/adapters'],
  ['#/settings/about/quit', 'settings', '#/settings/general/quit'],
  ['#/settings/diagnostics', 'settings', '#/settings/expert/diagnostics'],
  ['#/canvas', 'lighting', '#/lighting/layout'],
  ['#/effects', 'lighting', '#/lighting'],
  ['#/adapters', 'games', '#/games'],
  ['#/settings/library', 'modules', '#/modules'],
  ['#/settings/supported', 'modules', '#/modules'],
  ['#/settings/chroma', 'games', '#/games'],
  // Settings › Sound is the Audio page's Lighting and screens, its rows with
  // it; those of its Microphone effects card and its Wave Link card lead to the
  // default microphone's settings (none listed here: the overview).
  ['#/settings/sound', 'audio', '#/audio/lighting'],
  ['#/settings/sound/sound-sources', 'audio', '#/audio/lighting/sound-sources'],
  ['#/settings/sound/micfx-preset', 'audio', '#/audio'],
  ['#/settings/micfx', 'audio', '#/audio'],
  ['#/settings/sound/wavelink-rearm', 'audio', '#/audio'],
  ['#/settings/sound-now-playing', 'audio', '#/audio/lighting/sound-now-playing'],
  // The Modules page's Effects tab, for a while: the Audio page. A device there,
  // by its id: opened once a list has it (none here, so a toast says so, and the
  // address is the overview's).
  ['#/modules/effects', 'audio', '#/audio'],
  ['#/modules/devices/effects', 'audio', '#/audio'],
  ['#/modules/effects/wave3', 'audio', '#/audio'],
  // Not a page: Home.
  ['#/nope', 'home'],
];

describe('every route', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /**
   * A page of the whole site that records the website's files that fail to load
   * (with the API's 404s left to `real()`). `settled()` waits until none of them
   * is on its way: a page may load modules after its first frame (Settings loads
   * Appearance's), and leaving it then would abort them.
   */
  async function sitePage() {
    const p = await h.page({ width: 1440, height: 900, api: pretend() });
    /** @type {string[]} */
    const failed = [];
    /** @type {Set<import('playwright-core').Request>} */
    const pending = new Set();
    const site = (/** @type {import('playwright-core').Request} */ r) => !new URL(r.url()).pathname.startsWith('/api/');
    p.page.on('request', (r) => { if (site(r)) pending.add(r); });
    p.page.on('requestfinished', (r) => { pending.delete(r); });
    p.page.on('response', (r) => {
      const path = new URL(r.url()).pathname;
      if (r.status() >= 400 && !path.startsWith('/api/')) failed.push(`${r.status()} ${path}`);
    });
    p.page.on('requestfailed', (r) => {
      pending.delete(r);
      const path = new URL(r.url()).pathname;
      if (site(r)) failed.push(`failed ${path}: ${r.failure()?.errorText}`);
    });
    // A module's imports are asked for once it is read, so a graph loads in waves
    // with short gaps between them: settled is no file on its way for 100 ms.
    const settled = async () => {
      for (let quiet = 0, i = 0; quiet < 100 && i < 300; i++) {
        await new Promise((ok) => { setTimeout(ok, 10); });
        quiet = pending.size ? 0 : quiet + 10;
      }
    };
    return { ...p, failed, settled };
  }

  test('each route opens as a link of its own', async () => {
    const { page, context, problems, failed, settled } = await sitePage();
    for (const [hash, name, becomes] of ROUTES) {
      // A new page each time: another address in the same page only follows it.
      await page.goto('about:blank');
      await page.goto(`${h.url}/${hash}`);
      await shows(page, name);
      if (becomes) await until(page, (b) => location.hash === b, becomes);
      assert.match(await page.title(), / – Candela$/, hash);
      assert.deepEqual([...real(problems), ...failed], [], `${hash || 'no address'}`);
      await settled();
      assert.deepEqual(await skippedLevels(page), [], `${hash || 'no address'}: no heading level skipped`);
    }
    await context.close();
  });

  test('every route opens after the one before, in the same window', async () => {
    const { page, context, problems, failed } = await sitePage();
    await page.goto(`${h.url}/`);
    await shows(page, 'home');
    let before = 'home';
    for (const [hash, name, becomes] of ROUTES.filter(([hash]) => hash)) {
      await page.evaluate((x) => { location.hash = x; }, hash);
      await shows(page, name);
      // A page that sends its address elsewhere (Settings' old categories) does
      // so when it opens: right after another view of it, it may keep the view
      // and the address.
      if (becomes && name !== before) await until(page, (b) => location.hash === b, becomes);
      before = name;
      assert.deepEqual([...real(problems), ...failed], [], hash);
    }
    await context.close();
  });

  test('a dashboard window shows only its picture', async () => {
    const { page, context, problems, failed } = await sitePage();
    await page.goto(`${h.url}/#/screen/window%3A1`);
    await until(page, () => document.documentElement.classList.contains('screen-window'));
    await page.waitForTimeout(300);
    assert.equal(await page.evaluate(() => document.querySelector('#main > .page')), null, 'no page of the website');
    assert.deepEqual([...real(problems), ...failed], []);
    await context.close();
  });
});
