// "Import from other programs" on the Audio page (pages/audio-import.js,
// docs/protocols/device-settings-import.md): equalisers and audio settings
// found, grouped by program, each item with its table (found, Candela, how)
// and the device suggested ("Check" where it is a guess, none where Candela
// can't tell); a checkbox per output's or microphone's item, Select all / None
// per program; a headset's own settings only shown, with where to set them;
// "Import selected" sends every ticked item once and applies nothing. The
// saved presets then show in a device's settings, with Use and Remove.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start } from './harness.js';
import { changes, service } from './settings-service.js';

/** The whole chain of effects shown (Advanced), as this browser keeps it. */
const ADVANCED = { 'audio.effects-view': 'advanced' };

const skip = await skipReason();
const BOOT = '/test/browser/audio-boot.js';

const CONFIG = 'C:\\Program Files\\EqualizerAPO\\config\\config.txt';
const SONAR = 'C:\\ProgramData\\SteelSeries\\GG\\apps\\sonar\\db\\database.db';
const GHUB = 'C:\\Users\\me\\AppData\\Local\\LGHUB\\settings.db';

const BASS = { eq: { on: true, bands: [{ type: 'low_shelf', on: true, hz: 105, gain_db: 4, q: 0.71 }] }, gain: { on: true, db: -4 } };

/** A line of an item's table. @param {string} found @param {string | null} candela @param {string} quality @param {string | null} [why] */
const line = (found, candela, quality, why = null) => ({ found, from: null, candela, quality, why });

const FOUND = {
  searched: ['C:\\Program Files\\EqualizerAPO\\config', 'C:\\ProgramData\\SteelSeries\\GG\\apps\\sonar\\db', 'C:\\Users\\me\\AppData\\Local\\LGHUB'],
  outputs: [{ id: 'spk', name: 'Speakers', equalizer_apo: true }, { id: 'headset', name: 'Headset Earphone', equalizer_apo: false }],
  inputs: [{ id: 'wave3', name: 'Microphone (Wave:3)', equalizer_apo: false }],
  located: [{ program_name: 'Corsair iCUE', path: 'C:\\Users\\me\\AppData\\Roaming\\Corsair\\CUE5\\eq_presets', why: 'settings found, format not known' }],
  unknown: ['HyperX NGENUITY: where it keeps its equaliser isn’t known yet'],
  after: ['Switch off Equalizer APO on the outputs you now set in Candela, or both change the sound.'],
  programs: [
    {
      program: 'equalizer_apo', program_name: 'Equalizer APO', note: null,
      files: [{
        program: 'equalizer_apo', path: CONFIG, file: 'config.txt', modified: null, version: null, notes: [],
        items: [
          { key: 'any', name: 'For any output', target: 'output', labels: [], problem: null, importable: true, settings: BASS, enabled: null,
            match: { device: null, name: null, sure: false, why: null },
            lines: [line('Preamp: -4 dB', 'Output gain −4 dB', 'exact'), line('Filter: ON LSC 105 Hz Gain 4 dB', 'Low shelf 105 Hz +4 dB Q 0.71', 'approximate', 'a 6 dB-per-octave shelf with a centre'),
              line('GraphicEQ: 25 0; 40 1', null, 'left_out', 'a graphic equaliser Candela has no counterpart for')], notes: [] },
          { key: 'device:speakers', name: 'Speakers', target: 'output', labels: [], problem: null, importable: true, settings: BASS, enabled: null,
            match: { device: 'spk', name: 'Speakers', sure: false, why: 'matched by its name: check' }, lines: [line('Preamp: -4 dB', 'Output gain −4 dB', 'exact')], notes: [] },
        ],
      }],
    },
    {
      program: 'sonar', program_name: 'SteelSeries Sonar', note: 'Read from a copy: Sonar’s own database stays untouched.',
      files: [{
        program: 'sonar', path: SONAR, file: 'database.db', modified: null, version: '4', notes: [],
        items: [
          { key: 'config:7', name: 'Mic · Clear voice', target: 'microphone', labels: ['In use'], problem: null, importable: true,
            settings: { gate: { on: true, mode: 'level', threshold_db: -45 } }, enabled: true, match: { device: null, name: null, sure: false, why: null },
            lines: [line('Noise gate −45 dB', 'Noise gate on, opens at −45 dB', 'exact')], notes: [] },
          { key: 'config:8', name: 'Mic · Broken', target: 'microphone', labels: [], problem: 'its settings aren’t JSON', importable: false,
            settings: null, enabled: null, match: { device: null, name: null, sure: false, why: null }, lines: [], notes: [] },
        ],
      }],
    },
    {
      program: 'ghub', program_name: 'Logitech G HUB', note: null,
      files: [{
        program: 'ghub', path: GHUB, file: 'settings.db', modified: null, version: null, notes: [],
        items: [
          { key: 'centurion:1', name: 'PRO X 2 equaliser', target: 'headset', labels: [], problem: null, importable: false, settings: null, enabled: null,
            match: { device: 'lg:prox2', name: 'PRO X 2 LIGHTSPEED', sure: true, why: null },
            pointer: 'Set these yourself on the headset’s page in Candela (its Headset settings): the import never writes to a headset.',
            lines: [line('preset Shooter', 'Equaliser = Shooter', 'exact')], notes: [] },
        ],
      }],
    },
  ],
};

describe('Audio: import equalisers from other programs', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: BOOT }); });
  after(() => h?.close());

  test('items by program with their tables and devices; ticked ones imported together as saved presets; a headset only pointed to; nothing applied', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] } });
    state.micfx.saved = [];
    api['/api/audio/import'] = FOUND;
    api['POST /api/audio/import'] = (/** @type {{ body: any }} */ { body }) => {
      const results = body.items.map((/** @type {any} */ it) => {
        const item = FOUND.programs.flatMap((p) => p.files).flatMap((f) => f.items).find((x) => x.key === it.item);
        state.micfx.saved.push({ name: it.name, output: item?.target === 'output', from: 'Equalizer APO: x', device: it.device, settings: item?.settings, enabled: item?.enabled ?? null });
        return { path: it.path, item: it.item, ok: true, name: it.name, output: item?.target === 'output' };
      });
      return { ok: true, saved: results.length, results };
    };
    api['DELETE /api/micfx/saved'] = (/** @type {{ body: any }} */ { body }) => {
      state.micfx.saved = state.micfx.saved.filter((/** @type {any} */ p) => p.name !== body.name);
      return api['GET /api/micfx']();
    };
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api, stored: ADVANCED });
    // The speakers' settings open on the overview; Import is in the head of Other devices.
    await page.goto(`${h.url}/#/audio/devices/spk`);
    await page.locator('.au-panel[data-device="spk"] .afx-window').waitFor({ timeout: 8000 });
    assert.equal(await page.locator('[data-role="au-others"] [data-role="audio-import"]').count(), 1);
    // No saved presets yet: no row for them.
    assert.equal(await page.locator('[data-role="afx-saved"]').count(), 0);

    await page.locator('[data-role="audio-import"]').click();
    const dialog = page.getByRole('dialog');
    await dialog.locator('[data-item]').first().waitFor();
    const text = await dialog.innerText();
    for (const want of ['Equalizer APO', 'For any output', 'Low shelf 105 Hz +4 dB Q 0.71', 'Approximate', 'Left out', 'a graphic equaliser Candela has no counterpart for',
      'SteelSeries Sonar', 'In use', 'its settings aren’t JSON', 'Logitech G HUB', 'Equaliser = Shooter', 'the import never writes to a headset',
      '1 other program found, format not known', 'Switch off Equalizer APO']) {
      assert.ok(text.includes(want), `${want} in the dialog`);
    }
    const any = dialog.locator(`[data-item="${CONFIG.replaceAll('\\', '\\\\')}|any"]`);
    const speakers = dialog.locator(`[data-item="${CONFIG.replaceAll('\\', '\\\\')}|device:speakers"]`);
    const broken = dialog.locator(`[data-item="${SONAR.replaceAll('\\', '\\\\')}|config:8"]`);
    const headset = dialog.locator('[data-target="headset"]');
    // The guess is chosen and marked; where the file names no device, none is.
    assert.equal(await speakers.locator('select').inputValue(), 'spk');
    assert.equal(await speakers.locator('.imp-for .badge').innerText(), 'Check');
    assert.equal(await any.locator('select').inputValue(), '');
    // An item that can't be read, and a headset's settings, have no checkbox to tick.
    assert.equal(await broken.locator('input[type="checkbox"]').isDisabled(), true);
    assert.equal(await headset.locator('input[type="checkbox"]').count(), 0);
    assert.equal(await headset.locator('a[href="#/devices/lg%3Aprox2"]').count(), 1);

    // Nothing ticked: nothing sent.
    await page.locator('[data-role="import-selected"]').click();
    await page.getByText('Tick the items to import first.').waitFor();
    assert.equal(calls.filter((c) => c.method === 'POST').length, 0);

    // Select all ticks Equalizer APO's two; None unticks them; Sonar's usable one ticked by hand.
    await dialog.locator('[data-program="equalizer_apo"]').getByRole('button', { name: 'Select all' }).click();
    assert.equal(await dialog.locator('[data-program="equalizer_apo"] [data-item] input:checked').count(), 2);
    await dialog.locator('[data-program="equalizer_apo"]').getByRole('button', { name: 'None' }).click();
    assert.equal(await dialog.locator('[data-program="equalizer_apo"] [data-item] input:checked').count(), 0);
    await speakers.locator('input[type="checkbox"]').check();
    await speakers.locator('.imp-name input').fill('Speakers bass');
    await dialog.locator(`[data-item="${SONAR.replaceAll('\\', '\\\\')}|config:7"] input[type="checkbox"]`).check();
    await page.locator('[data-role="import-selected"]').click();
    await speakers.locator('.imp-result .note.ok').waitFor();
    assert.deepEqual(calls.filter((c) => c.method === 'POST').map((c) => c.body), [{ items: [
      { path: CONFIG, item: 'device:speakers', name: 'Speakers bass', device: 'spk' },
      { path: SONAR, item: 'config:7', name: 'Mic · Clear voice', device: null },
    ] }]);
    assert.equal(await speakers.locator('input[type="checkbox"]').isDisabled(), true, 'an item imported can’t be sent again');
    await dialog.getByRole('button', { name: 'Close', exact: true }).last().click();

    // The speakers' settings list the preset for them; the microphone's is a microphone's only.
    const saved = page.locator('.au-panel[data-device="spk"] [data-role="afx-saved"]');
    await saved.waitFor({ timeout: 8000 });
    assert.deepEqual(await saved.locator('li').evaluateAll((l) => l.map((x) => x.getAttribute('data-saved'))), ['Speakers bass']);
    await saved.locator('[data-role="afx-saved-use"]').click();
    await page.locator('cd-toast', { hasText: 'Saved preset Speakers bass used' }).waitFor();
    await saved.locator('[data-role="afx-saved-remove"]').click();
    await page.getByRole('dialog').getByRole('button', { name: 'Remove' }).click();
    await page.locator('cd-toast', { hasText: 'Saved preset Speakers bass removed' }).waitFor();
    await saved.waitFor({ state: 'detached' });

    // Nothing else was sent: no device changed but by Use, nothing written to the headset.
    assert.deepEqual(changes(calls), [
      `POST /api/audio/import ${JSON.stringify({ items: [{ path: CONFIG, item: 'device:speakers', name: 'Speakers bass', device: 'spk' }, { path: SONAR, item: 'config:7', name: 'Mic · Clear voice', device: null }] })}`,
      // The speakers' effects were off: Use turns them on.
      `PATCH /api/micfx ${JSON.stringify({ output: 'spk', settings: BASS, enabled: true })}`,
      `DELETE /api/micfx/saved ${JSON.stringify({ name: 'Speakers bass' })}`,
    ]);
    assert.deepEqual(problems, []);
    await context.close();
  });
  test('in Simple, the saved presets are in the list of presets, under Yours, and one is used from there', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] } });
    state.micfx.saved = [{ name: 'Speakers bass', output: true, from: 'Equalizer APO: x', device: 'spk', settings: BASS, enabled: null }];
    const { page, problems, context, calls } = await h.page({ width: 1440, height: 900, api });
    await page.goto(`${h.url}/#/audio/devices/spk`);
    const preset = page.locator('.au-panel[data-device="spk"] cd-select[data-role="afx-preset"] select');
    await preset.waitFor({ timeout: 8000 });
    assert.deepEqual(await preset.locator('optgroup').evaluateAll((g) => g.map((x) => [x.getAttribute('label'), [...x.querySelectorAll('option')].map((o) => o.textContent?.trim())])),
      [['Yours', ['Speakers bass']]]);
    await preset.selectOption('saved:Speakers bass');
    await page.locator('cd-toast', { hasText: 'Saved preset Speakers bass used' }).waitFor();
    assert.deepEqual(changes(calls), [`PATCH /api/micfx ${JSON.stringify({ output: 'spk', settings: BASS, enabled: true })}`]);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
