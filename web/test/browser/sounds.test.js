// The sound of an alert (<cd-sound-field>, editors/sound-field.js) in the whole
// website, as on Windows (the service faked): the list, Windows' own sound and
// Candela's; one is heard and stopped, and its volume saved; a file of the
// user's is read in the browser, cut to its first seconds and sent as a WAV file,
// one that can't be is turned down with the reason; a sound is deleted, with what
// has it named. Where Candela can't play sounds the rows aren't there. (The
// display's messages have the same field: osd.test.js.)
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, start, unnamedControls, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

const RULE = {
  id: 'a1', name: 'Pump stopped', enabled: true, when: 'stalled', signal: '', limit: 0, for_s: 5, hysteresis: 2, channels: [],
  notify: true, sound: 'windows', sound_volume: 80, profile: null, power: 'none', countdown_s: 60, state: 'ok',
};
const BUILT_IN = ['Ariel', 'Carme', 'Cascade', 'Chime', 'Elara', 'Europa', 'Iapetus', 'Io', 'Rhea', 'Salacia', 'Tethys',
  'Ambient', 'Simple 1', 'Simple 2', 'Decorative 1', 'Decorative 2', 'Strong', 'Alert', 'Strong alert', 'Urgent']
  .map((name) => ({ id: name.toLowerCase().replaceAll(' ', '-'), name, seconds: 1.5 }));

/** A WAV file: `seconds` of a tone at 8 kHz, or of silence. @param {number} seconds @param {number} [level] */
function wav(seconds, level = 8000) {
  const n = seconds * 8000;
  const b = Buffer.alloc(44 + n * 2);
  b.write('RIFF', 0); b.writeUInt32LE(36 + n * 2, 4); b.write('WAVEfmt ', 8);
  b.writeUInt32LE(16, 16); b.writeUInt16LE(1, 20); b.writeUInt16LE(1, 22);
  b.writeUInt32LE(8000, 24); b.writeUInt32LE(16000, 28); b.writeUInt16LE(2, 32); b.writeUInt16LE(16, 34);
  b.write('data', 36); b.writeUInt32LE(n * 2, 40);
  for (let i = 0; i < n; i++) b.writeInt16LE(Math.round(level * Math.sin(i / 3)), 44 + i * 2);
  return b;
}

describe('the sound of an alert', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /**
   * The alert's editor open. The service keeps the sounds sent to it (`sent`) and
   * what is saved (`saved`); a sound plays until it is stopped (`log`).
   * @param {{ sounds?: Record<string, unknown>, rule?: Record<string, unknown>, touch?: boolean, width?: number, height?: number }} [o]
   */
  async function editor({ sounds = {}, rule = {}, touch = false, width = 1280, height = 900 } = {}) {
    let current = { ...RULE, ...rule };
    let own = /** @type {any[]} */ ([]);
    /** @type {{ name: string | null, body: Buffer }[]} */
    const sent = [];
    /** @type {any[]} */
    const saved = [];
    /** @type {string[]} */
    const log = [];
    let stop = () => {};
    const p = await h.page({
      width, height, touch,
      api: pretend({
        '/api/alerts': () => ({ alerts: [current], log: [], limits: {}, demo: false }),
        'PUT /api/alerts/a1': (/** @type {any} */ { body }) => { saved.push(body); current = { ...current, ...body }; return current; },
        '/api/signals': { catalog: [], sensors: [], signals: {} },
        'GET /api/sounds': () => ({ supported: true, built_in: BUILT_IN, own, stored: 0, limits: { max_sounds: 50, max_seconds: 15 }, ...sounds }),
        'POST /api/sounds': (/** @type {any} */ { query, request }) => {
          sent.push({ name: query.get('name'), body: request.postDataBuffer() });
          if (query.get('name') === 'one too many.wav') return reply(409, { error: 'Candela keeps at most 50 sounds: delete some first' });
          const sound = { id: `00000000000000f${sent.length}`, name: String(query.get('name')).replace(/\.\w+$/, ''), seconds: 15, bytes: 9, used_by: [] };
          own.push({ ...sound, used_by: ['Pump stopped', 'Notifications'] });
          return reply(201, sound);
        },
        'POST /api/sounds/play': (/** @type {any} */ { body }) => {
          log.push(`play ${body.sound} ${body.volume}`);
          return new Promise((done) => { stop = () => done({ ok: true, finished: false }); });
        },
        'POST /api/sounds/stop': () => { log.push('stop'); stop(); return { ok: true }; },
        'DELETE /api/sounds/00000000000000f1': () => { own = []; return { ok: true, changed: ['Pump stopped', 'Notifications'] }; },
      }),
    });
    await liveService(p.page);
    await p.page.goto(`${h.url}/#/monitor/alerts`);
    await shows(p.page, 'monitor');
    await p.page.locator('cd-sensor-alerts cd-item').first().click();
    const dialog = p.page.getByRole('dialog', { name: 'Pump stopped' });
    await dialog.waitFor();
    return { ...p, dialog, sent, saved, log, sound: dialog.getByRole('combobox', { name: 'Sound' }) };
  }
  /** The first `n` requests of `log`: a button changes a moment before its request arrives. @param {string[]} log @param {number} n */
  async function asked(log, n) {
    for (let i = 0; log.length < n && i < 200; i++) await new Promise((ok) => setTimeout(ok, 20));
    return log;
  }
  /** What the list shows as chosen. @param {import('playwright-core').Locator} list */
  const chosen = (list) => list.evaluate((s) => /** @type {HTMLSelectElement} */ (s).selectedOptions[0]?.textContent);
  /** Chooses from a list as a mouse does. @param {import('playwright-core').Locator} list @param {string} label */
  async function pick(list, label) {
    await list.dispatchEvent('pointerdown');
    await list.selectOption({ label });
  }

  test('Windows’ default at first; one of Candela’s is heard, stopped and saved with its volume', async () => {
    const { page, dialog, problems, context, saved, log, sound } = await editor();
    assert.equal(await sound.inputValue(), 'windows');
    assert.deepEqual(await sound.evaluate((s) => [...s.children].map((c) => (c.tagName === 'OPTGROUP' ? [c.getAttribute('label'), c.children.length] : c.textContent))),
      ['Windows default', 'None', ['Candela', 20], 'Your own file…']);
    // Windows plays that one with its notification: it can be heard, not turned down.
    assert.equal(await dialog.getByRole('slider', { name: 'Volume' }).count(), 0);
    await dialog.getByRole('button', { name: 'Play' }).click();
    await dialog.getByRole('button', { name: 'Stop' }).click();
    await dialog.getByRole('button', { name: 'Play' }).waitFor();
    assert.deepEqual(await asked(log, 2), ['play windows 80', 'stop']);

    await pick(sound, 'Urgent');
    await dialog.getByRole('button', { name: 'Play' }).click();
    await dialog.getByRole('button', { name: 'Stop' }).click();
    await dialog.getByRole('button', { name: 'Play' }).waitFor();
    assert.deepEqual((await asked(log, 4)).slice(2), ['play urgent 80', 'stop']);

    await dialog.getByRole('spinbutton', { name: 'Volume in %' }).fill('35');
    await dialog.getByRole('spinbutton', { name: 'Volume in %' }).press('Enter');
    await dialog.getByRole('button', { name: 'Play' }).click();
    await dialog.getByRole('button', { name: 'Stop' }).waitFor();
    assert.deepEqual(await unnamedControls(page), []);
    // Saving closes the editor: the sound stops with it.
    await dialog.getByRole('button', { name: 'Save' }).click();
    await until(page, () => !document.querySelector('cd-sound-field'));
    assert.deepEqual([saved.length, saved[0].sound, saved[0].sound_volume], [1, 'urgent', 35]);
    assert.deepEqual((await asked(log, 6)).slice(4), ['play urgent 35', 'stop']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('another sound chosen stops the one heard; without a notice there is no sound to choose', async () => {
    const { dialog, problems, context, log, sound, saved } = await editor({ rule: { sound: 'ariel' } });
    await dialog.getByRole('button', { name: 'Play' }).click();
    await dialog.getByRole('button', { name: 'Stop' }).waitFor();
    await pick(sound, 'None');
    await dialog.getByRole('button', { name: 'Stop' }).waitFor({ state: 'detached' });
    assert.deepEqual(await asked(log, 2), ['play ariel 80', 'stop']);
    assert.equal(await dialog.getByRole('button', { name: 'Play' }).count(), 0);
    await dialog.getByRole('switch', { name: 'Notice' }).click();
    await sound.waitFor({ state: 'detached' });
    await dialog.getByRole('button', { name: 'Save' }).click();
    await dialog.waitFor({ state: 'detached' });
    assert.deepEqual([saved[0].notify, saved[0].sound], [false, 'none']);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a file of the user’s becomes a WAV file of its first seconds, chosen at once; deleting it names what has it', async () => {
    const { page, dialog, problems, context, sent, saved, sound } = await editor({ touch: true, width: 390, height: 780 });
    await pick(sound, 'Your own file…');
    const zone = dialog.getByRole('button', { name: 'Choose a sound file, or drop it here' });
    await zone.waitFor();
    // Below the fold on a phone: it comes into view, and so does what it says.
    const inView = (/** @type {string} */ selector) => until(page, (s) => {
      const box = document.querySelector(s)?.getBoundingClientRect();
      const foot = /** @type {HTMLElement} */ ([...document.querySelectorAll('dialog[open] cd-button')].at(-1)).getBoundingClientRect();
      return !!box && box.top > 0 && box.bottom <= foot.top + 1;
    }, selector);
    await inView('.kit-drop');
    const give = (/** @type {string} */ name, /** @type {Buffer} */ buffer, mimeType = 'audio/wav') => dialog.locator('input[type=file]').setInputFiles({ name, mimeType, buffer });
    await give('notes.txt', Buffer.from('hello'), 'text/plain');
    await dialog.getByText('notes.txt isn’t an audio file.').waitFor();
    await inView('.kit-drop-told .field-error');
    await give('broken.mp3', Buffer.from('not a sound at all'), 'audio/mpeg');
    await dialog.getByText('Candela can’t read broken.mp3.').waitFor();
    await inView('cd-file-drop > .field-error');
    await give('quiet.wav', wav(1, 0));
    await dialog.getByText('There is nothing to hear in quiet.wav.').waitFor();
    assert.equal(sent.length, 0);

    await give('Horn.wav', wav(20));
    await page.getByText('Only the first 15 seconds of Horn.wav are used.').waitFor();
    assert.equal(await chosen(sound), 'Horn');
    assert.equal(await zone.count(), 0);
    assert.equal(sent.length, 1);
    const [{ name, body }] = sent;
    assert.equal(name, 'Horn.wav');
    assert.equal(body.toString('latin1', 0, 4) + body.toString('latin1', 8, 16), 'RIFFWAVEfmt ');
    assert.deepEqual([body.readUInt16LE(22), body.readUInt32LE(24), body.readUInt16LE(34)], [1, 48000, 16], 'one channel, 48 kHz, 16 bit');
    assert.equal(body.length, 44 + 15 * 48000 * 2);
    // A finger's size.
    for (const label of ['Play', 'Delete “Horn”']) {
      const box = await dialog.getByRole('button', { name: label }).boundingBox();
      assert.ok(box && box.width >= 44 && box.height >= 44, `${label}: ${JSON.stringify(box)}`);
    }

    await dialog.getByRole('button', { name: 'Delete “Horn”' }).click();
    const ask = page.getByRole('dialog', { name: 'Delete “Horn”?' });
    await ask.getByText('In use: Pump stopped and Notifications.').waitFor();
    await ask.getByRole('button', { name: 'Delete' }).click();
    await ask.waitFor({ state: 'detached' });
    await until(page, () => /** @type {HTMLSelectElement | null} */ (document.querySelector('cd-sound-field select'))?.value === 'windows');
    assert.equal(await sound.getByRole('option', { name: 'Horn' }).count(), 0);
    await pick(sound, 'Io');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await dialog.waitFor({ state: 'detached' });
    assert.equal(saved[0].sound, 'io');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('what the service says against a file shows under the field; the sound stays as it was', async () => {
    const { dialog, context, sound } = await editor({ rule: { sound: 'io' } });
    await pick(sound, 'Your own file…');
    await dialog.locator('input[type=file]').setInputFiles({ name: 'one too many.wav', mimeType: 'audio/wav', buffer: wav(1) });
    await dialog.getByText('Candela keeps at most 50 sounds: delete some first').waitFor();
    await pick(sound, 'Io');
    await dialog.getByRole('button', { name: 'Choose a sound file, or drop it here' }).waitFor({ state: 'detached' });
    assert.ok(await dialog.getByRole('button', { name: 'Save' }).isDisabled(), 'nothing changed');
    await context.close();
  });

  test('a sound that is gone is said to be, and stays until another is chosen', async () => {
    const { dialog, problems, context, sound } = await editor({ rule: { sound: '00000000000000ff' } });
    assert.equal(await chosen(sound), 'Deleted sound');
    assert.equal(await dialog.getByRole('button', { name: 'Play' }).count(), 0);
    assert.ok(await dialog.getByRole('button', { name: 'Save' }).isDisabled());
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('where Candela can’t play sounds there are no rows, and no gap for them', async () => {
    const { page, dialog, problems, context, sound } = await editor({ sounds: { supported: false } });
    await dialog.getByRole('switch', { name: 'Notice' }).waitFor();
    assert.equal(await sound.count(), 0);
    assert.equal(await page.locator('cd-sound-field').evaluate((e) => getComputedStyle(e).display), 'none');
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
