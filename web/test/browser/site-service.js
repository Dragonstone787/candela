// A pretend service for the tests that run the whole website (js/main.js, the
// shell included): routes.test.js, shell.test.js and consistency.test.js. It
// answers the status, the appearance and the lists every page asks for first;
// anything else gets a 404, as from an older service, which the website falls
// back from.
import { firstWait, reply } from './harness.js';
import { service } from './appearance-service.js';

/**
 * The answers, by path (as the harness's `api`), with `more` on top of them.
 * @param {Record<string, unknown>} [more]
 */
export function pretend(more = {}) {
  const { api } = service();
  /** @type {Record<string, unknown>} */
  const known = {
    ...api,
    '/api/devices': [],
    '/api/layout': { devices: [] },
    '/api/effects': [],
    '/api/supported': { devices: [] },
    '/api/groups': [],
    '/api/profiles': { active: 'Default', selected: 'Default', profiles: ['Default'] },
    '/api/fans': { channels: [], sensors: [], presets: [] },
    '/api/lcds': [],
    '/api/capture/status': { installed: true },
    '/api/sensors': { readings: [], sources: [] },
    '/api/games': { games: [] },
    ...more,
  };
  // Anything else: 404, as from an older service.
  return new Proxy(known, {
    get: (t, k) => (typeof k !== 'string' || Object.hasOwn(t, k) ? t[/** @type {string} */ (k)] : k.startsWith('/api/') ? reply(404, { error: 'not here' }) : undefined),
  });
}

/**
 * The problems a page recorded, less the 404s of the API calls the pretend
 * service doesn't answer and its missing live connection.
 * @param {string[]} problems
 */
export const real = (problems) => problems.filter((p) => !/Failed to load resource: the server responded with a status of 404/.test(p)
  && !/WebSocket connection to '.*\/api\/live' failed/.test(p));

/**
 * Waits until the page `name` is on show (the router's `.page-<name>`), two
 * frames more, and the Now block's module, which loads after the first page.
 * A wait that fails says what the page held (describePage()).
 * @param {import('playwright-core').Page} page @param {string} name
 */
export async function shows(page, name) {
  await firstWait(page, async () => {
    await page.waitForFunction((n) => !!document.querySelector(`#main > .page-${n}:not([hidden])`), name, { timeout: 8000 });
    await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
    // The Now block loads just after the first page shows (shell/app.js): a test
    // that goes on to another load mustn't cut it off halfway.
    await page.waitForFunction(() => !!customElements.get('cd-now'), undefined, { timeout: 8000 });
  });
}

/**
 * The live connection for `page` (Playwright's WebSocket routes), as the service
 * keeps it: it opens, a heartbeat comes every second so it never goes quiet, and
 * the test sends what the service would (`send`, such as a status message). `said` is
 * what the page told it. With `refuse(true)` it closes every connection at once, as a
 * service that stopped.
 * @param {import('playwright-core').Page} page
 */
export async function liveService(page) {
  /** @type {Set<any>} */
  const open = new Set();
  /** @type {any[]} */
  const said = [];
  let refusing = false;
  await page.routeWebSocket(/\/api\/live$/, (ws) => {
    if (refusing) { ws.close(); return; }
    open.add(ws);
    ws.onMessage((m) => { said.push(JSON.parse(String(m))); });
    const beat = setInterval(() => {
      try { ws.send(JSON.stringify({ type: 'heartbeat' })); } catch { clearInterval(beat); open.delete(ws); }
    }, 1000);
    // A page closed with its context never says so: the beat mustn't keep the tests running.
    beat.unref();
    ws.onClose(() => { clearInterval(beat); open.delete(ws); });
  });
  return {
    said,
    /** @param {unknown} msg */
    send(msg) { for (const ws of open) ws.send(JSON.stringify(msg)); },
    /** @param {boolean} on */
    refuse(on) {
      refusing = on;
      if (on) for (const ws of [...open]) ws.close();
    },
  };
}
