// What the service notes about a file someone else made (js/lib/service-notes.js):
// one table for the shared file window, the theme import, the setup import and the
// profile import, in every language, and each of its sentences one the service writes.
import { afterEach, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { LANGUAGES, catalogue, setLanguage } from '../js/lib/i18n.js';
import { serviceNote } from '../js/lib/service-notes.js';
import { partLines } from '../js/pages/settings/backup-words.js';

afterEach(() => setLanguage('en'));

const ROOT = new URL('../../', import.meta.url);
const SOURCES = ['shared_files.rs', 'themes/import.rs', 'web/profile_files.rs']
  .map((f) => readFileSync(new URL(`crates/candela-daemon/src/${f}`, ROOT), 'utf8')).join('\n');

const WARNING = '`url` reaches another computer (192.0.2.7): save it only if you know that computer and trust the file';

test('the warning about another computer reads in every language, and so does each note', async () => {
  const english = catalogue()['shell.serviceNotes'];
  for (const { id } of LANGUAGES.filter((l) => l.id !== 'en')) {
    const own = (await import(`../js/i18n/${id}/shell.js`)).default['shell.serviceNotes'];
    assert.deepEqual(Object.keys(own).sort(), Object.keys(english).sort(), `${id}: every note`);
    setLanguage(id, { 'shell.serviceNotes': own });
    const said = serviceNote(WARNING);
    assert.notEqual(said, WARNING, id);
    assert.ok(said.includes('192.0.2.7') && said.includes('`url`'), `${id}: ${said}`);
    assert.ok(!/reaches another computer|trust the file/.test(said), `${id}: both halves translated: ${said}`);
  }
});

test('a note no message says stays as the service wrote it', () => {
  setLanguage('de', { 'shell.serviceNotes': { trust: '{why}: nur speichern, wenn …' } });
  assert.equal(serviceNote('something newer'), 'something newer');
});

test('the setup import says the warning from the same table', async () => {
  const own = (await import('../js/i18n/de/shell.js')).default['shell.serviceNotes'];
  setLanguage('de', { 'shell.serviceNotes': own });
  const { notes } = partLines({ id: 'games', notes: ['`path` is on a network share (\\\\nas\\logs)'] });
  assert.ok(notes.includes('`path` liegt auf einer Netzwerkfreigabe (\\\\nas\\logs)'), notes.join(' | '));
});

test('each English note is one the service writes', () => {
  for (const [key, text] of Object.entries(catalogue()['shell.serviceNotes'])) {
    // The fixed words between the placeholders, as the Rust source spells them.
    for (const part of String(text).split(/\{\w+\}/).filter((p) => p.length > 6)) {
      assert.ok(SOURCES.includes(part), `${key}: "${part}" is no longer in the service`);
    }
  }
});
