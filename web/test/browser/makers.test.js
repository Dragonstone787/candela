// Manufacturers' packages in a browser (pages/module-makers.js;
// docs/develop/api/makers.md): their cells on the Modules page, adding one from its
// repository or a file after looking at it, its sheet (what it drives and may send, its
// versions, later and skip, going back, removing), a version that may do more asked
// about first, their card in Settings › Updates, another PC, a phone's width.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { firstWait, reply, skipReason, start, unnamedControls, until } from './harness.js';

const skip = await skipReason();

/** In place of js/main.js: the router, the shell's frame, the Modules page and Settings. */
const BOOT = '/test/browser/makers-boot.js';
const FILES = {
  [BOOT]: `import { api, emit, route, store } from '../../js/core.js';
import '../../js/shell/app.js';
import '../../js/pages/modules.js';
import '../../js/pages/settings.js';
const s = await api.get('/api/status');
store.status = s;
emit('status', s);
window.addEventListener('hashchange', () => route());
route(false);
document.documentElement.dataset.booted = 'true';
`,
};

const PRODUCTS = [{
  id: 'hub_pro', name: 'Hub Pro', kind: 'controller', usb: ['1209:0001'], like: null, replaces: true,
  messages: [{ report: 'output', starts: '00 A0', length: 65, about: 'colours of up to 20 LEDs' }, { report: 'output', starts: '00 5A', length: 65, stores: true, about: 'keeps the colour' }],
  fans: [{ name: 'Fan', kind: 'fan', lowest: 20 }, { name: 'Pump', kind: 'pump', lowest: 40 }],
  screens: [{ name: 'Screen', width: 512, height: 200 }],
}];
/** A package as it is looked at. */
const PACKAGE = {
  sha256: 'ab12', id: 'example', name: 'Example Lighting', version: '1.0.0', about: 'Hubs.', website: 'https://example.com', support: 'https://example.com/support',
  key: '5353 67B5 2AEA 8E78', verified: false, products: PRODUCTS, repository: 'example/candela', installed: null, more: [],
};
/** An added one as `GET /api/makers` lists it. @param {Record<string, any>} [m] */
const added = (m = {}) => {
  const { id, name, version, about, website, support, key, verified, products, repository } = PACKAGE;
  return { id, name, version, about, website, support, key, verified, products, repository, on: true, stopped: null, previous: null, installed_at: 1_766_000_000, devices: [{ id: 'maker_example:1', name: 'Hub Pro', kind: 'controller' }], available: null, choice: null, went_back_from: null, gave_up: null, checked_at: 1_766_000_000, error: null, fans_off: false, ...m };
};
const NEWER = { version: '1.1.0', name: '', notes: '## Faster', url: 'https://github.com/example/candela/releases/tag/v1.1.0', published_at: '2026-12-20T10:00:00Z', prerelease: false, size: 9 };

/** The service; `state.makers` and `state.listed` change with what the page does. @param {{ makers?: any[], listed?: any[] }} state @param {Record<string, any>} [more] */
const service = (state, more = {}) => {
  const all = (/** @type {Record<string, any>} */ o = {}) => ({ makers: state.makers ?? [], listed: state.listed ?? [], ...o });
  const change = (/** @type {Record<string, any>} */ o) => () => { state.makers = [added({ .../** @type {any[]} */ (state.makers)[0], ...o })]; return all(); };
  return {
    api: {
      '/api/status': { this_pc: true, version: '0.2.0', platform: 'windows' },
      '/api/settings': { experimental_drivers: false, updates: { check: true, auto_install: false, channel: 'stable', repo: 'owner/candela' } },
      '/api/update': { state: 'idle', current: '0.2.0', repo: 'owner/candela', package: 'windows', available: null, choice: null },
      '/api/modules': { modules: [], found: [], search: true, decided: true, experimental_drivers: false },
      '/api/device-rules': { rules: [], refused: [], notes: [] },
      '/api/supported': [],
      '/api/devices': [],
      '/api/profiles': { active: 'Default', selected: 'Default', profiles: ['Default'] },
      'GET /api/makers': () => all(),
      '/api/firmware': { devices: {}, job: null, interrupted: [] },
      'POST /api/makers/look': PACKAGE,
      'POST /api/makers/look_at_file': { ...PACKAGE, repository: null, list_error: 'no answer' },
      'POST /api/makers': () => { state.makers = [added()]; return all({ id: 'example' }); },
      'DELETE /api/makers/example': () => { state.makers = []; return all(); },
      'PUT /api/makers/example': (/** @type {{ body: any }} */ { body }) => change({ on: body.on, devices: [] })(),
      ...more,
    },
    all, change,
  };
};

/** @typedef {import('playwright-core').Page} Page */
const SHEET = 'cd-sheet.mb-sheet .kit-sheet';
/** @param {Page} page @param {string} name */
const sheetSays = (page, name) => until(page, ([s, n]) => {
  const el = document.querySelector(s);
  return (el && el.getClientRects().length ? el.querySelector('h2')?.textContent?.trim() ?? '' : '') === n;
}, [SHEET, name]);
/** The changes a page asked for. @param {{ method: string, path: string, body?: unknown }[]} calls */
const changes = (calls) => calls.filter((c) => c.method !== 'GET').map((c) => `${c.method} ${c.path} ${JSON.stringify(c.body ?? null)}`);

describe('Manufacturers’ packages', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: BOOT, files: FILES }); });
  after(async () => { await h?.close(); });

  /** @param {string} hash @param {ReturnType<typeof service>} s @param {{ width?: number, height?: number, touch?: boolean, wait?: string }} [o] */
  async function open(hash, s, { width = 1440, height = 900, touch, wait = '[data-part="this-pc"]' } = {}) {
    const p = await h.page({ width, height, touch, api: s.api });
    await firstWait(p.page, async () => {
      await p.page.goto(`${h.url}/${hash}`);
      await p.page.locator(wait).first().waitFor({ timeout: 8000 });
    });
    return p;
  }

  test('added from its repository: looked at first, then its own sheet; switched off, removed', async () => {
    const s = service({}, { 'POST /api/makers/look': (/** @type {{ body: any }} */ { body }) => (body.repository.includes('none') ? reply(400, { error: 'there is no public repository example/none on GitHub' }) : PACKAGE) });
    const { page, problems, calls, context } = await open('#/modules', s);
    assert.equal(await page.locator('[data-part="makers"]').count(), 0, 'nothing to say without one');
    await page.getByRole('link', { name: /^Add package/ }).click();
    await sheetSays(page, 'Add a manufacturer’s package');
    const field = page.getByLabel('Repository on GitHub');
    await field.fill('example/none');
    await page.keyboard.press('Enter');
    await page.getByText('There is no public repository example/none on GitHub').waitFor();
    await field.fill('github.com/example/candela');
    await page.keyboard.press('Enter');
    const sheet = page.locator(SHEET);
    await sheet.getByText('Nobody checked who made this.').waitFor();
    assert.match(await sheet.innerText(), /Example Lighting\s+1\.0\.0\s+Not verified/);
    assert.match(await sheet.locator('[data-part="products"]').innerText(), /Hub Pro\s*1209:0001\s*Candela’s own driver leaves it to the package\s*Fan: at least 20 % · Pump: at least 40 %/);
    await sheet.locator('[data-part="messages"] summary').click();
    assert.deepEqual(await sheet.locator('.mk-sends li').allInnerTexts().then((l) => l.map((x) => x.replace(/\s+/g, ' '))), ['00 A0 Colours of up to 20 LEDs', '00 5A Keeps the colour · stored in the device']);
    assert.deepEqual(changes(calls).filter((c) => !c.includes('/look')), [], 'only looked at');
    await sheet.getByRole('button', { name: 'Add', exact: true }).click();
    await sheetSays(page, 'Example Lighting');
    assert.equal(await page.evaluate(() => location.hash), '#/modules/maker/example');
    const cell = page.locator('[data-part="makers"] .mb-here');
    assert.match(await cell.innerText(), /Example Lighting\s+Hub Pro/);
    assert.equal(await sheet.locator('[data-part="here"] a').getAttribute('href'), '#/devices/maker_example%3A1');
    // Off, then removed after a question.
    await sheet.getByRole('switch').click();
    await until(page, () => /Off/.test(document.querySelector('[data-part="makers"] .mb-state')?.textContent ?? ''));
    await sheet.getByRole('button', { name: 'More for Example Lighting' }).click();
    await page.getByRole('menuitem', { name: 'Remove…' }).click();
    await page.getByRole('dialog', { name: 'Remove Example Lighting?' }).getByRole('button', { name: 'Remove' }).click();
    await until(page, () => location.hash === '#/modules' && !document.querySelector('[data-part="makers"]'));
    assert.deepEqual(changes(calls).slice(-3), ['POST /api/makers {"sha256":"ab12"}', 'PUT /api/makers/example {"on":false}', 'DELETE /api/makers/example null']);
    assert.deepEqual(problems.filter((p) => !/status of 400/.test(p)), [], 'nothing amiss but the refusal asked for');
    await context.close();
  });

  test('a manufacturer’s link fills the repository in and asks nothing by itself; a file is looked at too', async () => {
    const { page, problems, calls, context } = await open('#/modules/add/example/candela', service({}), { wait: 'cd-maker-add' });
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('cd-maker-add cd-input input'))?.value === 'example/candela');
    assert.deepEqual(changes(calls), []);
    await page.locator('cd-maker-add input[type="file"]').setInputFiles({ name: 'example-1.0.0.candela-maker', mimeType: 'application/octet-stream', buffer: Buffer.from('package') });
    await page.locator(SHEET).getByText('Example Lighting').waitFor();
    await page.locator(SHEET).getByText('The list of manufacturers couldn’t be loaded').waitFor();
    assert.deepEqual(calls.filter((c) => c.method === 'POST').map((c) => c.path), ['/api/makers/look_at_file']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a newer version: later, skip, offered again; one that may do more is asked about, then installed; going back', async () => {
    const more = [{ kind: 'message', starts: '00 B0', about: 'the ring' }, { kind: 'usb', id: '1209:0002' }];
    /** @type {{ makers: any[] }} */
    const state = { makers: [added({ available: NEWER })] };
    const s = service(state);
    Object.assign(s.api, {
      'POST /api/makers/example/choice': (/** @type {{ body: any }} */ { body }) => s.change({ choice: body.choice === 'offer' ? null : body.choice === 'later' ? { kind: 'later', until: 1_798_761_600 } : { kind: 'skip' } })(),
      'POST /api/makers/example/install': (/** @type {{ body: any }} */ { body }) => {
        if (body.version === '1.1.0' && !body.agreed) return s.all({ asks: more });
        s.change(body.version === '1.1.0' ? { version: '1.1.0', previous: '1.0.0', available: null } : { version: '1.0.0', available: NEWER, choice: { kind: 'went_back' }, went_back_from: '1.1.0' })();
        return s.all({ asks: [] });
      },
      '/api/makers/example/versions': () => ({ versions: [{ ...NEWER, installed: state.makers[0].version === '1.1.0', older: false },
        { ...NEWER, version: '1.0.0', notes: '', installed: state.makers[0].version === '1.0.0', older: state.makers[0].version !== '1.0.0' },
        { ...NEWER, version: '0.9.0', installed: false, older: true, withdrawn: 'it stops the pump' }] }),
    });
    const { page, problems, calls, context } = await open('#/modules/maker/example', s, { wait: 'cd-maker' });
    const sheet = page.locator(SHEET);
    const line = sheet.locator('.mk-version');
    const cell = (/** @type {string} */ text) => until(page, (x) => document.querySelector('[data-part="makers"] .mb-state')?.textContent === x, text);
    const pick = async (/** @type {string} */ name) => {
      await line.getByRole('button', { name: 'More for 1.1.0' }).click();
      await page.getByRole('menuitem', { name }).click();
    };
    await cell('1.1.0 ready');
    await pick('Later');
    await cell('Hub Pro');
    await pick('Offer it again');
    await cell('1.1.0 ready');
    await pick('Skip this version');
    await line.getByText('Skipped').waitFor();
    await pick('Offer it again');
    await cell('1.1.0 ready');
    await pick('What’s new');
    await page.getByRole('dialog', { name: 'Example Lighting 1.1.0' }).getByText('Faster').waitFor();
    await page.keyboard.press('Escape');

    const install = line.getByRole('button', { name: 'Install 1.1.0' });
    await install.click();
    const ask = page.getByRole('dialog', { name: 'Install Example Lighting 1.1.0?' });
    await ask.locator('li').first().waitFor();
    assert.deepEqual(await ask.locator('li').allInnerTexts(), ['Sends something new: the ring', 'Opens another device: 1209:0002']);
    await ask.getByRole('button', { name: 'Cancel' }).click();
    assert.match(await line.innerText(), /Version 1\.0\.0/);
    await install.click();
    await ask.getByRole('button', { name: 'Install' }).click();
    await until(page, () => /Version 1\.1\.0/.test(document.querySelector('.mk-version')?.textContent ?? ''));

    await sheet.getByText('Other versions').click();
    const old = sheet.locator('cd-item[data-version="1.0.0"]');
    await old.getByRole('button', { name: 'Go back to 1.0.0' }).waitFor();
    assert.equal(await sheet.locator('cd-item[data-version="0.9.0"]').getByRole('button', { name: /^Go back/ }).isDisabled(), true, 'withdrawn');
    // Notes a release doesn't have are never asked for: they would be Candela's own.
    await old.getByRole('button', { name: /^What’s new/ }).click();
    await page.getByRole('dialog', { name: 'Example Lighting 1.0.0' }).waitFor();
    await page.keyboard.press('Escape');
    await old.getByRole('button', { name: 'Go back to 1.0.0' }).click();
    await sheet.getByText('You went back from 1.1.0.').waitFor();
    // The list follows.
    await old.getByText('Installed').waitFor();
    assert.deepEqual(calls.filter((c) => c.path.startsWith('/api/update/notes')), []);
    assert.deepEqual(changes(calls).filter((c) => c.includes('/install')), ['{"version":"1.1.0"}', '{"version":"1.1.0"}', '{"version":"1.1.0","agreed":true}', '{"version":"1.0.0"}'].map((b) => `POST /api/makers/example/install ${b}`));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('what is wrong with one shows; a device here without its package is offered one; the search finds both name and device', async () => {
    const s = service({
      makers: [added({ products: [{ ...PRODUCTS[0], replaces: false, waits: true }], stopped: 'version 1.0.0 was withdrawn: it stops the pump', devices: [], fans_off: true, gave_up: '1.2.0', error: 'GitHub answered 500' })],
      listed: [{ id: 'acme', name: 'Acme', website: 'https://acme.example', repository: 'acme/candela' }],
    });
    const { page, problems, context } = await open('#/modules', s, { wait: '[data-part="makers"] .mb-here' });
    assert.deepEqual(await page.locator('[data-part="makers"] .mb-here').evaluateAll((l) => l.map((e) => [e.querySelector('.mb-name')?.textContent, e.querySelector('.mb-state')?.textContent])), [['Acme', 'For a device you have'], ['Example Lighting', 'Doesn’t run']]);
    assert.equal(await page.locator('[data-listed="acme"] a').getAttribute('href'), '#/modules/add/acme/candela');
    assert.deepEqual(await unnamedControls(page), []);
    await page.locator('[data-maker="example"] a.mb-name').click();
    await sheetSays(page, 'Example Lighting');
    const text = await page.locator('.mk-notes').innerText();
    assert.match(text, /withdrawn: it stops the pump/);
    assert.match(text, /Version 1\.2\.0 kept crashing/);
    assert.match(text, /GitHub answered 500/);
    assert.doesNotMatch(text, /left alone/, 'nothing of it runs anyway');
    assert.match(await page.locator(`${SHEET} [data-part="products"]`).innerText(), /Runs only with experimental drivers on/);
    const search = page.getByLabel('Find a device, brand, module or USB id');
    for (const q of ['Hub Pro', '1209:0001', 'example li']) {
      await search.fill(q);
      await page.locator('.mb-result', { hasText: 'Example Lighting' }).waitFor();
    }
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the navigation and Settings’ Updates tab have a dot while a newer version waits, and not once it is skipped', async () => {
    const s = service({ makers: [added({ available: NEWER })] });
    const packages = () => (s.all().makers[0]?.available && !s.all().makers[0].choice ? ['Example Lighting 1.1.0'] : []);
    s.api['/api/update'] = () => ({ state: 'idle', current: '0.2.0', repo: 'owner/candela', package: 'windows', available: null, choice: null, packages: packages() });
    s.api['POST /api/makers/example/choice'] = (/** @type {{ body: any }} */ { body }) => s.change({ choice: { kind: body.choice } })();
    const { page, problems, context } = await open('#/settings/updates', s, { wait: '#setting-maker-example' });
    const nav = page.locator('[data-part="nav-item"][data-page="settings"]');
    await nav.locator('.shell-dot').waitFor();
    assert.equal(await nav.getAttribute('aria-label'), 'Settings, New: Example Lighting 1.1.0');
    assert.equal(await page.locator('.st-news').getAttribute('aria-label'), 'New: Example Lighting 1.1.0');
    await page.goto(`${h.url}/#/modules/maker/example`);
    await page.locator(SHEET).locator('.mk-version').getByRole('button', { name: 'More for 1.1.0' }).click();
    await page.getByRole('menuitem', { name: 'Skip this version' }).click();
    await until(page, () => !document.querySelector('[data-part="nav-item"][data-page="settings"] .shell-dot'));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Settings › Updates has a card with them', async () => {
    const s = service({ makers: [added({ available: NEWER }), added({ id: 'second', name: 'Second' })] });
    Object.assign(s.api, { 'POST /api/makers/example/install': () => { s.change({ version: '1.1.0', available: null })(); return s.all({ asks: [] }); } });
    const { page, problems, calls, context } = await open('#/settings/updates', s, { wait: '#updates-makers cd-setting-row' });
    const card = page.locator('#updates-makers');
    assert.match(await card.innerText(), /Example Lighting\s+1\.1\.0 ready\s+Install/);
    assert.match(await card.innerText(), /Second\s+1\.0\.0 · Up to date/);
    assert.equal(await card.locator('#setting-maker-second a').getAttribute('href'), '#/modules/maker/second');
    await card.getByRole('button', { name: 'Install 1.1.0' }).click();
    await until(page, () => /1\.1\.0 · Up to date/.test(document.querySelector('#setting-maker-example')?.textContent ?? ''));
    assert.deepEqual(changes(calls), ['POST /api/makers/example/install {"version":"1.1.0"}']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  /** `GET /api/firmware`'s versions of the pretended hub, newest first. */
  const FW = [
    { version: '1.4.0', kind: 'security', date: '2026-12-20', notes: 'The pump starts more quietly.', page: 'https://example.com/support', from: null, withdrawn: null, cannot: null, installed: false, older: false },
    { version: '1.3.0', kind: 'normal', date: '2026-10-02', notes: '', page: '', from: null, withdrawn: null, cannot: null, installed: true, older: false },
    { version: '1.2.0', kind: 'normal', date: '2026-08-02', notes: '', page: '', from: null, withdrawn: null, cannot: null, installed: false, older: true },
  ];
  const HUB = 'maker_example:1';
  /** A service with one such device. @param {Record<string, any>} [d] @param {Record<string, any>} [more] */
  const withFirmware = (d = {}, more = {}) => {
    const f = {
      devices: { [HUB]: { maker: 'example', product: 'hub_pro', name: 'Hub Pro', installed: '1.3.0', newest: '1.4.0', newer: true, minutes: 3, choice: /** @type {any} */ (null), withdrawn: null, versions: FW, ...d } },
      job: /** @type {any} */ (null), interrupted: /** @type {any[]} */ ([]),
    };
    const s = service({ makers: [added()] }, {
      'GET /api/firmware': () => f,
      '/api/update': () => ({ state: 'idle', current: '0.2.0', repo: 'owner/candela', package: 'windows', available: null, choice: null, packages: f.devices[HUB].choice ? [] : ['Hub Pro 1.4.0'], firmware: !!f.job || !!f.interrupted.length }),
      'POST /api/firmware/choice': (/** @type {{ body: any }} */ { body }) => {
        f.devices[HUB].choice = body.choice === 'offer' ? null : body.choice === 'later' ? { kind: 'later', until: 1_798_761_600 } : { kind: 'skip' };
        return f;
      },
      'POST /api/firmware/install': (/** @type {{ body: any }} */ { body }) => {
        f.job = { maker: 'example', product: 'hub_pro', name: 'Hub Pro', to: body.version, percent: 43, state: 'running', restarting: false, error: null, at: 7 };
        return f;
      },
      ...more,
    });
    return { s, f };
  };

  test('new firmware for a device: later, skip, an older one, installed after a question; its end is said once', async () => {
    const { s, f } = withFirmware();
    const { page, problems, calls, context } = await open('#/settings/updates', s, { wait: '[data-firmware]' });
    const row = page.locator('[data-firmware]');
    assert.match(await row.innerText(), /Hub Pro\s+1\.4\.0 ready\s+Security\s+Install/);
    assert.deepEqual(await unnamedControls(page), []);
    const pick = async (/** @type {string} */ name) => {
      await row.getByRole('button', { name: 'More for Hub Pro' }).click();
      await page.getByRole('menuitem', { name }).click();
    };
    await pick('Later');
    await row.getByText(/^Until /).waitFor();
    await until(page, () => !document.querySelector('[data-part="nav-item"][data-page="settings"] .shell-dot'));
    await pick('Offer it again');
    await until(page, () => !!document.querySelector('[data-part="nav-item"][data-page="settings"] .shell-dot'));
    await pick('Skip this version');
    await row.getByText('Skipped').waitFor();
    await pick('Offer it again');
    await pick('What’s new');
    await page.getByRole('dialog', { name: 'Hub Pro 1.4.0' }).getByText('The pump starts more quietly.').waitFor();
    await page.keyboard.press('Escape');
    // An older one too; not without a yes.
    await pick('Go back to 1.2.0');
    await page.getByRole('dialog', { name: 'Go back to firmware 1.2.0 on Hub Pro?' }).getByRole('button', { name: 'Cancel' }).click();
    assert.deepEqual(changes(calls).filter((c) => c.includes('/install')), []);
    await row.getByRole('button', { name: 'Install 1.4.0' }).click();
    const ask = page.getByRole('dialog', { name: 'Install firmware 1.4.0 on Hub Pro?' });
    assert.match(await ask.innerText(), /up to 3 minutes/);
    await ask.getByRole('button', { name: 'Install' }).click();
    // On every page while it runs, and no second one meanwhile.
    await page.getByText('Hub Pro: installing firmware 1.4.0, 43 %').waitFor();
    assert.equal(await row.getByRole('button', { name: 'Install 1.4.0' }).isDisabled(), true);
    await page.goto(`${h.url}/#/modules`);
    await page.getByText('Hub Pro: installing firmware 1.4.0, 43 %').waitFor();
    f.job = { ...f.job, percent: 100, state: 'done' };
    f.devices[HUB] = { ...f.devices[HUB], installed: '1.4.0', newest: /** @type {any} */ (null), versions: FW.map((v) => ({ ...v, installed: v.version === '1.4.0' })) };
    await page.getByText('Hub Pro has firmware 1.4.0 now').waitFor();
    await until(page, () => !/installing firmware/.test(document.body.textContent ?? ''));
    assert.deepEqual(changes(calls).filter((c) => c.includes('/install')), ['POST /api/firmware/install {"maker":"example","product":"hub_pro","version":"1.4.0"}']);
    assert.deepEqual(changes(calls).filter((c) => c.includes('/choice')).map((c) => JSON.parse(c.slice(c.indexOf('{'))).choice), ['later', 'offer', 'skip', 'offer']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('an update that was cut off is on every page until it is finished; a failed one says why once', async () => {
    const { s, f } = withFirmware();
    f.interrupted = [{ maker: 'example', product: 'hub_pro', name: 'Hub Pro', to: '1.4.0', at: 5 }];
    const { page, problems, calls, context } = await open('#/modules', s, { width: 390, height: 844, touch: true });
    await page.getByText('The update of Hub Pro was cut off').waitFor();
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0);
    f.interrupted = [];
    await page.getByRole('button', { name: 'Finish it' }).click();
    await page.getByText('Hub Pro: installing firmware 1.4.0, 43 %').waitFor();
    f.job = { ...f.job, state: 'failed', error: 'the device refused the file' };
    await page.getByText('Hub Pro: firmware 1.4.0 isn’t installed').waitFor();
    await page.getByText('The device refused the file').waitFor();
    assert.deepEqual(changes(calls), ['POST /api/firmware/install {"maker":"example","product":"hub_pro","version":"1.4.0"}']);
    await page.getByRole('button', { name: 'Dismiss' }).click();
    await page.reload();
    await page.locator('[data-part="this-pc"]').first().waitFor();
    assert.equal(await page.getByText('isn’t installed').count(), 0, 'once');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a version newer than the installed one is installed, not gone back to; the one the newest needs first is the row’s button', async () => {
    // 1.1.0 is installed; 1.4.0 needs 1.2.0 first; 1.3.0 is newer too; 1.0.0 is a step back.
    const v = (/** @type {string} */ version, /** @type {Record<string, any>} */ more = {}) => ({ ...FW[2], version, older: false, ...more });
    const { s } = withFirmware({ installed: '1.1.0', versions: [
      v('1.4.0', { cannot: 'not_for_it', from: '1.2' }), v('1.3.0'), v('1.2.0'), v('1.1.0', { installed: true }), v('1.0.0', { older: true }),
    ] });
    const { page, problems, calls, context } = await open('#/settings/updates', s, { wait: '[data-firmware]' });
    const row = page.locator('[data-firmware]');
    assert.match(await row.innerText(), /Needs version 1\.2 first/);
    await row.getByRole('button', { name: 'More for Hub Pro' }).click();
    const items = await page.getByRole('menuitem').allInnerTexts();
    assert.deepEqual(items.filter((i) => /1\.[0-4]/.test(i)), ['Install 1.3.0', 'Go back to 1.0.0']);
    await page.getByRole('menuitem', { name: 'Install 1.3.0' }).click();
    await page.getByRole('dialog', { name: 'Install firmware 1.3.0 on Hub Pro?' }).getByRole('button', { name: 'Cancel' }).click();
    await row.getByRole('button', { name: 'Install 1.2.0' }).click();
    await page.getByRole('dialog', { name: 'Install firmware 1.2.0 on Hub Pro?' }).getByRole('button', { name: 'Install' }).click();
    await page.getByText('Hub Pro: installing firmware 1.2.0, 43 %').waitFor();
    assert.deepEqual(changes(calls), ['POST /api/firmware/install {"maker":"example","product":"hub_pro","version":"1.2.0"}']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a cut-off update of a device that is gone: put away after one question, from this PC only', async () => {
    const { s, f } = withFirmware({}, {
      'POST /api/firmware/forget': (/** @type {{ body: any }} */ { body }) => {
        f.interrupted = f.interrupted.filter((b) => b.product !== body.product);
        return f;
      },
    });
    // No version left to go on with: the way out is still there.
    f.interrupted = [{ maker: 'example', product: 'hub_pro', name: 'Hub Pro', to: null, at: 5 }];
    const { page, problems, calls, context } = await open('#/modules', s);
    await page.getByText('The update of Hub Pro was cut off').waitFor();
    assert.equal(await page.getByRole('button', { name: 'Dismiss' }).count(), 0, 'no cross');
    await page.getByRole('button', { name: 'I don’t have it any more' }).click();
    const ask = page.getByRole('dialog', { name: 'Forget the update of Hub Pro?' });
    await ask.getByRole('button', { name: 'Cancel' }).click();
    assert.deepEqual(changes(calls), []);
    await page.getByRole('button', { name: 'I don’t have it any more' }).click();
    await page.getByRole('dialog', { name: 'Forget the update of Hub Pro?' }).getByRole('button', { name: 'Forget it' }).click();
    await until(page, () => !/was cut off/.test(document.body.textContent ?? ''));
    assert.deepEqual(changes(calls), ['POST /api/firmware/forget {"maker":"example","product":"hub_pro"}']);
    assert.deepEqual(problems, []);
    await context.close();
    const far = withFirmware({}, { '/api/status': { this_pc: false, version: '0.2.0', platform: 'windows' } });
    far.f.interrupted = [{ maker: 'example', product: 'hub_pro', name: 'Hub Pro', to: '1.4.0', at: 5 }];
    const b = await open('#/modules', far.s);
    await b.page.getByText('The update of Hub Pro was cut off').waitFor();
    assert.equal(await b.page.getByRole('button', { name: 'I don’t have it any more' }).count(), 0);
    await b.context.close();
  });

  test('what Candela can’t install has the maker’s page or the reason; nothing from another PC', async () => {
    const elsewhere = withFirmware({ versions: [{ ...FW[0], cannot: 'elsewhere' }, FW[1]] });
    const a = await open('#/settings/updates', elsewhere.s, { wait: '[data-firmware]' });
    assert.equal(await a.page.locator('[data-firmware]').getByRole('link', { name: 'How to get it' }).getAttribute('href'), 'https://example.com/support');
    assert.equal(await a.page.getByRole('button', { name: 'Install 1.4.0' }).count(), 0);
    await a.context.close();
    const locked = withFirmware({ withdrawn: 'it stops the pump', versions: [{ ...FW[0], cannot: 'experimental' }, FW[1]] });
    const b = await open('#/settings/updates', locked.s, { wait: '[data-firmware]' });
    assert.match(await b.page.locator('[data-firmware]').innerText(), /was withdrawn: it stops the pump[\s\S]*Turn on experimental drivers/);
    await b.context.close();
    const far = withFirmware({}, { '/api/status': { this_pc: false, version: '0.2.0', platform: 'windows' } });
    const c = await open('#/settings/updates', far.s, { wait: '[data-firmware]' });
    assert.equal(await c.page.getByRole('button', { name: 'Install 1.4.0' }).isDisabled(), true);
    assert.deepEqual([...a.problems, ...b.problems, ...c.problems], []);
    await c.context.close();
  });

  test('from another PC it is only shown; an older service has none; a phone’s width', async () => {
    const s = service({ makers: [added({ available: NEWER })] }, { '/api/status': { this_pc: false, version: '0.2.0', platform: 'windows' } });
    const other = await open('#/modules/maker/example', s, { wait: 'cd-maker', width: 390, height: 844, touch: true });
    assert.equal(await other.page.getByRole('link', { name: /^Add package/ }).count(), 0);
    assert.equal(await other.page.locator(`${SHEET} .mk-version`).getByRole('button', { name: 'Install 1.1.0' }).isDisabled(), true);
    assert.equal(await other.page.locator(SHEET).getByRole('switch').isDisabled(), true);
    assert.equal(await other.page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0);
    assert.deepEqual(other.problems, []);
    await other.context.close();
    const old = await open('#/modules', service({}, { 'GET /api/makers': reply(404, '') }));
    assert.equal(await old.page.getByRole('link', { name: /^Add package/ }).count(), 0);
    await old.context.close();
  });
});
