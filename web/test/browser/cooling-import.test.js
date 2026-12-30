// "Import from other programs" on the Cooling page's Curves (fan-import.js,
// docs/protocols/fan-profile-import.md): each curve found with what Candela
// would save, the sensor it follows chosen where the match is sure and asked
// for where it isn't, what is left out; a curve that isn't one Candela curve
// can't be ticked; "Import selected" waits for every sensor to be chosen,
// sends the choices of each ticked curve and points to the new curve under
// Curves with the reminder to stop the other program, and applies nothing.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

const STOP = 'The other program still controls these fans: stop the other program from controlling them.';

/** A curve offer as the service lists it. @param {string} key @param {any} outcome @param {any[]} sources @param {Record<string, unknown>} [more] */
const offer = (key, outcome, sources, more = {}) => ({
  key, name: key.replace(/^curve:/, ''), kind: 'graph', outcome, sources, notes: [], importable: outcome.type === 'curve', needs_accept: false,
  outputs: [{ id: '/lpc/nct6799d/control/1', name: 'CPU radiator fans (Fan #2, PWM)', match: { device: null, channel: null, name: null, sure: false, why: 'pick the channel' } }],
  left_out: [{ what: '“CPU radiator fans”: response time 3 s up, 15 s down', why: 'no equivalent' }],
  ...more,
});

const PLAN = { type: 'curve', points: [[40, 25], [82, 100]], combine: 'max', hysteresis: 3, error: 0, exact: true };

/** The service's answer: one FanControl file with a sure match, one to pick, and one that isn't a curve. */
const FOUND = {
  searched: ['C:\\Program Files (x86)\\FanControl\\Configurations'],
  stop_other: STOP,
  room: { curves: 31, calculated: 32 },
  located: [{ program_name: 'Argus Monitor', path: 'HKEY_CURRENT_USER\\Software\\Argotronic\\Argus Monitor', why: 'not known yet' }],
  files: [{
    program: 'fan_control', program_name: 'FanControl', path: 'C:\\FanControl\\Configurations\\userConfig.json', file: 'userConfig.json',
    version: 286, newer: false, active: true, backup: false, idle: ['Fan #4'], notes: [],
    offers: [
      offer('curve:CPU radiator fans', PLAN, [{ id: '/amdcpu/0/temperature/2', match: { signal: 'cpu.temp', signal_name: 'CPU', sure: true } }]),
      offer('curve:Water', PLAN, [{ id: 'HWInfo/Loop/Water', name: 'Water', match: { signal: null, sure: false, why: 'a plugin’s sensor: pick Candela’s' } }]),
      offer('curve:Warmest', { type: 'highest', curves: [{ ...PLAN, name: 'By processor', inputs: [{}] }, { ...PLAN, name: 'By card', points: [[30, 30], [70, 90]], inputs: [{}] }] },
        [{ id: '/amdcpu/0/temperature/2', match: { signal: 'cpu.temp', signal_name: 'CPU', sure: true } }], { importable: true }),
      offer('curve:Chassis airflow', { type: 'no', why: 'the highest of different curves', members: [] }, []),
    ],
  }],
};

describe('Cooling: import from other programs', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('curves found are shown with their translation; a sensor to pick is asked for; saving applies nothing', async () => {
    /** @type {any[]} */
    const posts = [];
    const fans = {
      channels: [], presets: [], curves: [],
      sensors: [{ id: 'cpu.temp', name: 'CPU', unit: '°C', value: 50 }, { id: 'sensor:hwinfo/loop', name: 'Loop · Water', unit: '°C', value: 31 }],
      safety: { enabled: true },
    };
    const api = pretend({
      '/api/fans': () => fans,
      '/api/fans/import': FOUND,
      'POST /api/fans/import': (/** @type {{ body: any }} */ { body }) => {
        posts.push(body);
        if (body.offer === 'curve:Warmest') return { ok: true, curve: { id: 'c2', name: 'By processor' }, curves: [{ id: 'c2', name: 'By processor' }, { id: 'c3', name: 'By card' }], outputs: [], stop_other: STOP };
        return { ok: true, curve: { id: 'c1', name: 'Water', points: PLAN.points, channels: [] }, outputs: [], stop_other: STOP };
      },
    });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await liveService(page);
    await page.goto(`${h.url}/#/cooling/curves`);
    await shows(page, 'cooling');
    await page.locator('[data-role="fan-import"]').first().click();
    const dialog = page.getByRole('dialog');
    await dialog.locator('[data-offer]').first().waitFor();
    const text = await dialog.innerText();
    for (const want of ['FanControl · userConfig.json', 'In use', '40 °C → 25 %, 82 °C → 100 %', 'hysteresis 3 °C', 'response time 3 s up, 15 s down', 'Fan #4', '1 other program found, format not known']) {
      assert.ok(text.includes(want), `${want} in the dialog`);
    }
    // The sure match is chosen; the plugin's sensor waits for a pick; the mix can't be saved.
    const cpu = dialog.locator('[data-offer="curve:CPU radiator fans"]');
    assert.equal(await cpu.locator('select').inputValue(), 'cpu.temp');
    const water = dialog.locator('[data-offer="curve:Water"]');
    assert.equal(await water.locator('select').inputValue(), '');
    const mix = dialog.locator('[data-offer="curve:Chassis airflow"]');
    assert.ok((await mix.innerText()).includes('Not one Candela curve'));
    assert.equal(await mix.locator('input[type="checkbox"]').isDisabled(), true);

    // Ticked without its sensor: not yet, and nothing is sent.
    await water.locator('input[type="checkbox"]').first().check();
    await dialog.locator('[data-role="import-selected"]').click();
    await dialog.locator('[data-role="import-status"] .note').waitFor();
    assert.ok((await dialog.locator('[data-role="import-status"]').innerText()).includes('choose a Candela sensor for Water'));
    assert.deepEqual(posts, []);

    // "Select all" and "None" for the program.
    await dialog.getByRole('button', { name: 'Select all' }).click();
    assert.equal(await cpu.locator('input[type="checkbox"]').first().isChecked(), true);
    await dialog.getByRole('button', { name: 'None' }).click();
    assert.equal(await water.locator('input[type="checkbox"]').first().isChecked(), false);

    await water.locator('select').selectOption('sensor:hwinfo/loop');
    await water.locator('input[type="checkbox"]').first().check();
    await dialog.locator('[data-role="import-selected"]').click();
    await water.locator('.note.ok').waitFor();
    assert.deepEqual(posts, [{ path: FOUND.files[0].path, offer: 'curve:Water', sensors: { 'HWInfo/Loop/Water': 'sensor:hwinfo/loop' }, approximate: false, accept_error: false }]);
    const after = await water.innerText();
    assert.ok(after.includes('Open it under Curves') && after.includes('stop the other program'), after);
    assert.equal(await water.locator('a[href="#/cooling/curves/c1"]').count(), 1);
    // The highest of two curves: both are shown, and both are saved for one fan to follow.
    const both = dialog.locator('[data-offer="curve:Warmest"]');
    const shown = await both.innerText();
    for (const want of ['The highest of these counts', 'By processor', '40 °C → 25 %', 'By card', '30 °C → 30 %, 70 °C → 90 %']) assert.ok(shown.includes(want), `${want} in ${shown}`);
    await both.locator('input[type="checkbox"]').first().check();
    await dialog.locator('[data-role="import-selected"]').click();
    await both.locator('.note.ok').waitFor();
    assert.equal(posts.length, 2);
    assert.deepEqual(await both.locator('.imp-result a').evaluateAll((as) => as.map((a) => [a.textContent, a.getAttribute('href')])),
      [['By processor', '#/cooling/curves/c2'], ['By card', '#/cooling/curves/c3']]);
    // Nothing else was sent: no channel was set.
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
