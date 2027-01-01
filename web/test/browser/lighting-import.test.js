// "Import from other programs" on the Profiles page (lighting-import.js,
// docs/protocols/lighting-profile-import.md): profiles found, grouped by
// program, each with its devices, what they show, the Candela device suggested
// ("Check" where it is a guess, none where Candela can't tell) and what is left
// out; a checkbox per profile and per device (only sure matches start ticked,
// and a profile with them), Select all / None per program; devices without LEDs
// set up are offered, marked;
// "Import selected" refuses a ticked device without a Candela device (never a
// silent guess), then sends every ticked profile once, shows each result, and
// applies nothing.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

const FIGHT = 'The other program still drives these devices, and two programs on one device fight.';

/** A device of a profile as the service lists it. @param {string} key @param {string} name @param {any} match @param {Record<string, unknown>} [more] */
const device = (key, name, match, more = {}) => ({
  key, name, hint: { name }, importable: true, notes: [], left_out: [],
  pieces: [{ from: 'CYCLE on ZONE_PRIMARY', what: 'Spectrum cycle, 0.2 turns per second', place: 'the main lights', approx: null, opacity: 1 }],
  match, preview: match.device ? { device: match.device, name: 'G815', layers: ['Spectrum cycle, 0.2 turns per second on zone 1'], left_out: [], notes: [] } : null,
  ...more,
});

const FOUND = {
  searched: ['C:\\Users\\me\\AppData\\Local\\LGHUB'],
  fight: FIGHT,
  devices: [{ id: 'lg:g815', name: 'G815', vendor: 'Logitech', kind: 'keyboard', leds: 104 }, { id: 'lg:g600', name: 'G600', vendor: 'Logitech', kind: 'mouse', leds: 1 },
    { id: 'cl:cpro', name: 'Commander Pro', vendor: 'Corsair', kind: 'controller', leds: 0 }],
  located: [{ program_name: 'SignalRGB', path: 'C:\\Users\\me\\AppData\\Local\\VortxEngine', why: 'settings found, format not known' }],
  programs: [
    {
      program: 'ghub', program_name: 'Logitech G HUB',
      files: [{
        program: 'ghub', path: 'C:\\Users\\me\\AppData\\Local\\LGHUB\\settings.db', file: 'settings.db', version: '2026.6.981214', notes: [],
        profiles: [
          { key: 'profile:p1', name: 'Desktop · Default', labels: ['In use'], left_out: [], notes: [], importable: true, devices: [
            device('g815', 'G815', { device: 'lg:g815', name: 'G815', sure: false, why: 'by its model name G815: check' }),
            device('g600', 'G600', { device: null, sure: false, why: 'no Logitech device called G600 here: choose the device' }),
          ] },
          { key: 'profile:p2', name: 'Racing · Default', labels: [], left_out: [], notes: [], importable: true, devices: [
            device('g815', 'G815', { device: 'lg:g815', name: 'G815', sure: true }, { left_out: [{ what: 'RIPPLE on ZONE_PRIMARY', why: 'an effect Candela has no counterpart for' }] }),
          ] },
        ],
      }],
    },
    {
      program: 'icue', program_name: 'Corsair iCUE',
      files: [{ program: 'icue', path: 'C:\\x\\broken.cueprofile', file: 'broken.cueprofile', problem: 'this kind of export can’t be read yet', profiles: [] }],
    },
  ],
};

describe('Profiles: import lighting from other programs', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('profiles by program with their devices; ticked ones imported together; nothing applied', async () => {
    /** @type {any[]} */
    const posts = [];
    const api = pretend({
      '/api/lighting/import': FOUND,
      'POST /api/lighting/import': (/** @type {{ body: any }} */ { body }) => {
        posts.push(body);
        return { ok: true, saved: 2, fight: FIGHT, results: body.items.map((/** @type {any} */ it, /** @type {number} */ i) => ({ ok: true, path: it.path, profile: it.profile, name: i ? 'Racing · Default' : 'Desktop · Default', devices: [] })) };
      },
    });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/profiles`);
    await shows(page, 'profiles');
    // Import › From other programs…
    await page.locator('[data-role="import"]').click();
    await page.getByRole('menuitem', { name: /From other programs…/ }).click();
    const dialog = page.getByRole('dialog');
    await dialog.locator('[data-profile]').first().waitFor();
    const text = await dialog.innerText();
    for (const want of ['Logitech G HUB', 'Desktop · Default', 'In use', 'Spectrum cycle, 0.2 turns per second', 'by its model name G815: check',
      'RIPPLE on ZONE_PRIMARY', 'Corsair iCUE', 'this kind of export can’t be read yet', '1 other program found, format not known', 'two programs on one device fight']) {
      assert.ok(text.includes(want), `${want} in the dialog`);
    }
    const first = dialog.locator('[data-profile="C:\\\\Users\\\\me\\\\AppData\\\\Local\\\\LGHUB\\\\settings.db|profile:p1"]');
    const g815 = first.locator('[data-device="g815"]');
    const g600 = first.locator('[data-device="g600"]');
    // The guess is chosen and marked; the device Candela can't tell is left for the user.
    assert.equal(await g815.locator('select').inputValue(), 'lg:g815');
    assert.equal(await g815.locator('.badge').innerText(), 'Check');
    assert.equal(await g815.locator('input[type="checkbox"]').isChecked(), false, 'a guess waits for the user');
    assert.equal(await g600.locator('select').inputValue(), '');
    assert.equal(await g600.locator('input[type="checkbox"]').isChecked(), false);
    // A profile starts ticked like its devices: the first has none ticked, the second its sure one.
    const heads = dialog.locator('[data-program="ghub"] [data-profile] > .imp-head input');
    assert.equal(await heads.nth(0).isChecked(), false);
    assert.equal(await heads.nth(1).isChecked(), true);
    // Unticking its last ticked device unticks the profile; ticking it again ticks it.
    const sure = dialog.locator('[data-program="ghub"] [data-profile]').nth(1).locator('.imp-device input[type="checkbox"]:not([disabled])').first();
    await sure.uncheck();
    assert.equal(await heads.nth(1).isChecked(), false, 'no device ticked: nothing to import');
    await sure.check();
    assert.equal(await heads.nth(1).isChecked(), true);
    // A device without LEDs set up is offered, marked so.
    assert.ok((await g600.locator('select').innerText()).includes('Commander Pro (Corsair) · 0 LEDs, set up on Devices first'));

    // Select all ticks both G HUB profiles; a ticked device without a Candela device stops the import.
    await dialog.locator('[data-program="ghub"]').getByRole('button', { name: 'Select all' }).click();
    assert.equal(await dialog.locator('[data-program="ghub"] [data-profile] > .imp-head input:checked').count(), 2);
    await g600.locator('input[type="checkbox"]').check();
    await page.locator('[data-role="import-selected"]').click();
    await page.getByText('choose a Candela device for G600').waitFor();
    assert.equal(posts.length, 0, 'nothing sent while a device has no place');

    // Picking the mouse ticks it, the keyboard is confirmed by ticking it; then
    // everything ticked goes in one request.
    await g600.locator('select').selectOption('lg:g600');
    await g815.locator('input[type="checkbox"]').check();
    await first.locator('.imp-name input').fill('My desk');
    await page.locator('[data-role="import-selected"]').click();
    await first.locator('.imp-result .note.ok').waitFor();
    assert.deepEqual(posts, [{ items: [
      { path: 'C:\\Users\\me\\AppData\\Local\\LGHUB\\settings.db', profile: 'profile:p1', name: 'My desk', devices: { g815: 'lg:g815', g600: 'lg:g600' } },
      { path: 'C:\\Users\\me\\AppData\\Local\\LGHUB\\settings.db', profile: 'profile:p2', name: 'Racing · Default', devices: { g815: 'lg:g815' } },
    ] }]);
    assert.equal(await first.locator('a[href="#/profiles/Desktop%20%C2%B7%20Default"]').count(), 1);
    // None unticks the program's profiles.
    await dialog.locator('[data-program="ghub"]').getByRole('button', { name: 'None' }).click();
    assert.equal(await dialog.locator('[data-program="ghub"] [data-profile] > .imp-head input:checked').count(), 0);
    // Nothing else was sent: no profile switched.
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Aura’s memory: every stick offered as one choice, and the import sends them all for it', async () => {
    /** @type {any[]} */
    const posts = [];
    const sticks = [{ id: 'dram:58', name: 'FURY (0x58)', vendor: 'Kingston', kind: 'memory', leds: 8 }, { id: 'dram:59', name: 'FURY (0x59)', vendor: 'Kingston', kind: 'memory', leds: 8 }];
    const found = {
      searched: [], located: [], devices: sticks,
      programs: [{ program: 'aura', program_name: 'ASUS Armoury Crate', files: [{ program: 'aura', path: 'C:\\Aura\\LastProfile.xml', file: 'LastProfile.xml', notes: [], profiles: [
        { key: 'profile', name: 'Aura', labels: [], left_out: [], notes: [], importable: true, devices: [
          device('dimm', 'DIMM', { device: 'dram:58', name: 'FURY (0x58)', sure: false, why: 'all 2 memory sticks: check', also: ['dram:59'] }),
        ] },
      ] }] }],
    };
    const api = pretend({
      '/api/lighting/import': found,
      'POST /api/lighting/import': (/** @type {{ body: any }} */ { body }) => { posts.push(body); return { ok: true, saved: 1, results: [{ ok: true, name: 'Aura', devices: [] }] }; },
    });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/profiles`);
    await shows(page, 'profiles');
    await page.locator('[data-role="import"]').click();
    await page.getByRole('menuitem', { name: /From other programs…/ }).click();
    const dimm = page.getByRole('dialog').locator('[data-device="dimm"]');
    await dimm.waitFor();
    const sel = dimm.locator('select');
    assert.equal(await sel.locator('option:checked').innerText(), 'All 2 memory sticks');
    assert.ok((await dimm.innerText()).includes('all 2 memory sticks: check'));
    await dimm.locator('input[type="checkbox"]').check();
    await page.locator('[data-role="import-selected"]').click();
    await page.getByRole('dialog').locator('.imp-result .note.ok').waitFor();
    assert.deepEqual(posts[0].items[0].devices, { dimm: ['dram:58', 'dram:59'] });
    // One stick picked instead: that one.
    await sel.selectOption('dram:59');
    await page.locator('[data-role="import-selected"]').click();
    for (let i = 0; i < 80 && posts.length < 2; i += 1) await page.waitForTimeout(50);
    assert.deepEqual(posts[1].items[0].devices, { dimm: 'dram:59' });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('in German, the warning, how a device was matched and why something is left out are German; the folder is asked for above', async () => {
    const fight = 'The other program still drives these devices, and two programs on one device fight. Close it or turn its lighting off before switching to the imported profile: the Devices page offers “Stop and keep off” for the programs it knows. Armoury Crate, iCUE and G HUB put their own lighting back each time they start.';
    for (const [found, want] of [
      [{ ...FOUND, fight }, ['Das andere Programm steuert diese Geräte noch', 'nach seinem Modellnamen G815: Prüfe es', 'kein Logitech-Gerät namens G600 hier: Wähle das Gerät', 'ein Effekt, für den Candela kein Gegenstück hat']],
      [{ searched: ['C:\\Users\\me\\AppData\\Local\\LGHUB'], devices: [], located: [], programs: [] }, ['Nenne oben einen anderen Ordner']],
    ]) {
      const api = pretend({ '/api/lighting/import': found });
      // The service's setting: German.
      const appearance = /** @type {() => Promise<any>} */ (api['GET /api/appearance']);
      api['GET /api/appearance'] = async () => ({ ...(await appearance()), language: 'de' });
      const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
      await liveService(page);
      await page.goto(`${h.url}/#/profiles`);
      await shows(page, 'profiles');
      await page.locator('[data-role="import"]').click();
      await page.getByRole('menuitem', { name: /Aus anderen Programmen…/ }).click();
      const dialog = page.getByRole('dialog');
      await dialog.getByText(/** @type {string[]} */ (want)[0], { exact: false }).first().waitFor();
      const text = await dialog.innerText();
      for (const w of /** @type {string[]} */ (want)) assert.ok(text.includes(w), `${w} in the dialog`);
      assert.ok(!text.includes('two programs on one device fight') && !text.includes(' below'), 'nothing of it in English');
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });
});
