// "Import from other programs" (pages/gpu-import.js) on the Performance page's
// Presets tab, with the whole website on a Windows service: MSI Afterburner's
// slot with what Candela would set; GPU Tweak III's profiles with their slider
// values as the file has them and the sentence that they aren't imported, a
// curve that can't be added yet (why, said once, and its checkbox off), an
// exported file with its badge, a file that can't be read, and a curve that
// can be added: ticked, with a name that isn't free refused before anything is
// sent, then saved under its own name by "Import selected" through
// `POST /api/gpu/import` with the profile's number as its set. Nothing else is
// sent.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';
import { gpu } from './gpu-cards.js';

const skip = await skipReason();

const ID = 'nvml:GPU-1';
const CARD = gpu(ID, 'NVIDIA GeForce RTX 4090', 'nvidia', {}, {
  core_clock_max: { supported: true, writable: true, step: 15, changed: false, field: 'core_clock_max_mhz', unit: 'MHz', current: 3150, default: 3150, min: 210, max: 3150 },
});

/** GPU Tweak III's slider values and an eight-point curve, as `read` has them. */
const READ = {
  element: 'Profile', model: 'ROG-STRIX-RTX4090-O24G', gpu_clock_mhz: 2640, memory_clock_mhz: 21002, power_target_pct: 90, temp_target_c: 80,
  curve: [[800, 1700], [850, 1850], [875, 1950], [900, 2100], [925, 2100], [950, 2100], [975, 2100], [1000, 2100]],
  curve_mode: 1, exchanged: true, curve_problem: null, unreadable: [], never: ['voltage'],
};
const SAVES = 'Adding it saves a preset only. Applying it is the usual change, with “Keep these values?” after.';
const NO_STOCK = 'Candela needs this card’s stock V/F curve to translate it, and doesn’t read that from the card yet';
const tweak = {
  program: 'gpu_tweak', program_name: 'ASUS GPU Tweak III', modified: 300, builtin_mode: false, fit: 'folder', exported: false, model_match: true,
};

const IMPORT = {
  available: true, searched: ['C:\\Program Files (x86)\\ASUS\\GPUTweakIII\\TuningProfiles'], unmatched: [], reapply: 'They put their own values back each time they start.',
  cards: [{
    gpu: ID, name: CARD.name, notes: [],
    profiles: [
      {
        ...tweak, path: 'C:\\TP\\10DE2684\\User Mode.xml', file: 'User Mode.xml', set: '0', label: 'User Mode', importable: false,
        why_not: `Only the V/F curve is imported from GPU Tweak III, and this one can’t be: ${NO_STOCK}.`,
        read: READ,
        translation: {
          values: {}, lines: [], curve: null, refused: null,
          skipped: [{ what: 'V/F curve', why: NO_STOCK }, { what: 'voltage settings', why: 'Candela never imports GPU Tweak III’s voltage settings' }],
          notes: ['This file holds its curve’s voltages and clocks exchanged, as files made for GPU Tweak III’s import do: Candela read it the right way round.', SAVES],
        },
        notes: [],
      },
      {
        ...tweak, path: 'C:\\Users\\me\\Desktop\\User Mode.xml', file: 'User Mode.xml', set: '0', label: 'User Mode', fit: 'chosen', exported: true, importable: true, why_not: null,
        read: { ...READ, exchanged: false },
        translation: {
          values: { core_clock_max_mhz: 2100, core_offset_mhz: 300 }, refused: null, skipped: [], notes: [SAVES],
          lines: [
            { setting: 'core_clock_max', field: 'core_clock_max_mhz', value: 2100, unit: 'MHz', from: 'the curve’s flat top: 2100 MHz from 900 mV' },
            { setting: 'core_offset', field: 'core_offset_mhz', value: 300, unit: 'MHz', from: '2100 MHz less the stock 1800 MHz at 900 mV (this card’s stock curve)' },
          ],
          curve: { shape: 'flattened', flat_mhz: 2100, knee_mv: 900, offset_mhz: 300, stock_from: 'this card’s stock curve', stock_at_knee_mhz: 1800, faster_below: { mhz: 0, mv: 850 }, least_below: { mhz: 0, mv: 850 }, best_mhz: null, warning: null },
        },
        notes: ['An exported file doesn’t say which card it is for: it is added to this card, the one the import was opened from.', 'Its model text, ROG-STRIX-RTX4090-O24G, names this card.'],
      },
      {
        ...tweak, path: 'C:\\TP\\10DE2684\\Silent Mode.xml', file: 'Silent Mode.xml', set: null, label: 'Silent Mode', builtin_mode: true, importable: false,
        why_not: 'This file can’t be read: no GPU Tweak III profile in it', problem: 'no GPU Tweak III profile in it', notes: [],
      },
    ],
  }],
};

/** The service, and what the page posted. */
function service() {
  /** @type {any[]} */
  const posted = [];
  const api = pretend({
    '/api/status': { this_pc: true, version: '0.1.19', platform: 'windows' },
    '/api/gpu': { gpus: [CARD], presets: {}, profile_presets: {}, apply_at_start: false, trials: {} },
    '/api/gpu/import': IMPORT,
    'POST /api/gpu/import': (/** @type {any} */ c) => { posted.push(c.body); return { preset: { id: 'gpu-tweak-user-mode', name: c.body.name, values: {} } }; },
  });
  return { api, posted };
}

/** Text with its spaces made one. @param {import('playwright-core').Locator} l */
const text = async (l) => (await l.innerText()).replace(/\s+/g, ' ').trim();

describe('importing GPU Tweak III’s profiles', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('slider values shown, not imported; a curve that can be added saved by its number', async () => {
    const { api, posted } = service();
    const { page, problems, context, calls } = await h.page({ api });
    await liveService(page);
    await page.goto(`${h.url}/#/performance/${encodeURIComponent(ID)}/presets`);
    await shows(page, 'performance');
    await page.getByRole('button', { name: 'Import from other programs' }).click();
    const dlg = page.locator('dialog[open]');
    await dlg.locator('.imp-item').nth(2).waitFor({ timeout: 8000 });
    const blocks = dlg.locator('.imp-item');

    // The card folder's profile: why it can't be added, once; its values as read.
    const first = await text(blocks.nth(0));
    assert.match(first, /ASUS GPU Tweak III · User Mode/);
    assert.match(first, /Only the V\/F curve is imported from GPU Tweak III, and this one can’t be: Candela needs this card’s stock V\/F curve/);
    assert.equal(first.split('stock V/F curve').length, 2, `said once: ${first}`);
    assert.match(first, /As the file has them: Card: ROG-STRIX-RTX4090-O24G Boost clock 2,640 MHz Memory clock 21,002 MHz Power target 90 % Temperature target 80 °C/);
    assert.match(first, /Its own V\/F curve: 8 points, 800 to 1000 mV \(stored exchanged, read the right way round\)/);
    assert.match(first, /Boost clock, memory clock, power target and temperature target are shown as the file has them, not imported: what GPU Tweak III stores there isn’t confirmed yet\./);
    assert.match(first, /Left out: voltage settings — Candela never imports/);
    assert.equal(await blocks.nth(0).locator('input[type="checkbox"]').isDisabled(), true);

    // The exported file: its badge, the card it goes to, what Candela would set.
    const second = await text(blocks.nth(1));
    assert.match(second, /Exported file/);
    assert.match(second, /Candela would set: Core clock limit 2,?100 MHz/);
    assert.match(second, /names this card/);
    assert.match(second, /shown as the file has them, not imported/);

    // A file that can't be read: why, and no button.
    const third = await text(blocks.nth(2));
    assert.match(third, /Built-in mode/);
    assert.match(third, /This file can’t be read: no GPU Tweak III profile in it/);
    assert.equal(third.split('can’t be read').length, 2, `said once: ${third}`);
    assert.equal(await blocks.nth(2).locator('input[type="checkbox"]').count(), 0);
    assert.deepEqual(await unnamedControls(page), []);

    // "Select all" ticks only what can be added; a taken name is refused first.
    await dlg.getByRole('button', { name: 'Select all' }).click();
    assert.equal(await blocks.nth(1).locator('input[type="checkbox"]').isChecked(), true);
    assert.equal(await blocks.nth(0).locator('input[type="checkbox"]').isChecked(), false);
    const name = blocks.nth(1).locator('input[type="text"]');
    assert.equal(await name.inputValue(), 'GPU Tweak User Mode');
    await name.fill('Default');
    await dlg.locator('[data-role="import-selected"]').click();
    await dlg.locator('[data-role="import-status"] .note').waitFor();
    assert.match(await text(dlg.locator('[data-role="import-status"]')), /card’s own defaults/);
    assert.deepEqual(posted, []);
    await name.fill('GPU Tweak User Mode');
    await dlg.locator('[data-role="import-selected"]').click();
    const end = Date.now() + 8000;
    while (!posted.length && Date.now() < end) await new Promise((ok) => setTimeout(ok, 50));
    assert.deepEqual(posted, [{ gpu: ID, path: 'C:\\Users\\me\\Desktop\\User Mode.xml', set: '0', name: 'GPU Tweak User Mode' }]);
    assert.ok(!calls.some((c) => c.method !== 'GET' && !(c.method === 'POST' && c.path === '/api/gpu/import')), `nothing else sent: ${JSON.stringify(calls.filter((c) => c.method !== 'GET'))}`);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Afterburner’s profiles come first, as GPU Tweak III’s are only shown', async () => {
    const { api } = service();
    const card = IMPORT.cards[0];
    const burner = {
      program: 'afterburner', program_name: 'MSI Afterburner', path: 'C:\\AB\\Profiles\\VEN_10DE.cfg', file: 'VEN_10DE.cfg', modified: 100, set: 'Profile1', label: 'Profile1',
      at_start: false, fit: 'place', importable: true, why_not: null, notes: [],
      translation: { values: { core_offset_mhz: 150 }, refused: null, skipped: [], notes: [], lines: [{ setting: 'core_offset', field: 'core_offset_mhz', value: 150, unit: 'MHz', from: 'Profile1' }] },
    };
    api['/api/gpu/import'] = { ...IMPORT, cards: [{ ...card, profiles: [...card.profiles, burner] }] };
    const { page, problems, context } = await h.page({ api });
    await liveService(page);
    await page.goto(`${h.url}/#/performance/${encodeURIComponent(ID)}/presets`);
    await shows(page, 'performance');
    assert.match(String(await page.getByRole('button', { name: 'Import from other programs' }).getAttribute('title')), /^Profiles saved by MSI Afterburner for this card \(those of ASUS GPU Tweak III are shown, not imported yet\)$/);
    await page.getByRole('button', { name: 'Import from other programs' }).click();
    const dlg = page.locator('dialog[open]');
    await dlg.locator('.imp-program').nth(1).waitFor({ timeout: 8000 });
    assert.deepEqual(await dlg.locator('.imp-program').evaluateAll((els) => els.map((el) => el.getAttribute('data-program'))), ['MSI Afterburner', 'ASUS GPU Tweak III']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
