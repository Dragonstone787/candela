// @ts-check
// The demo keeps nothing in the browser before the visitor does something in it (web/demo/hold.js).
import { describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { holdWrites } from '../demo/hold.js';
import { startOver } from '../demo/state.js';

/** A browser's storage: its methods on a prototype it shares with another one, as localStorage and sessionStorage do. */
function browser(/** @type {[string, string][]} */ before = []) {
  class Fake {
    /** @type {Map<string, string>} */
    kept = new Map();
    get length() { return this.kept.size; }
    /** @param {number} i */ key(i) { return [...this.kept.keys()][i] ?? null; }
    /** @param {string} k */ getItem(k) { return this.kept.get(k) ?? null; }
    /** @param {string} k @param {string} v */ setItem(k, v) { this.kept.set(k, String(v)); }
    /** @param {string} k */ removeItem(k) { this.kept.delete(k); }
  }
  const storage = new Fake(), other = new Fake(), inputs = new EventTarget();
  for (const [k, v] of before) storage.kept.set(k, v);
  let told = 0;
  holdWrites(/** @type {any} */ (storage), { methods: Fake.prototype, inputs, real: (e) => !('byScript' in e), kept: () => { told++; } });
  const press = (kind = 'pointerdown', more = {}) => inputs.dispatchEvent(Object.assign(new Event(kind), more));
  return { storage, other, press, told: () => told, kept: () => Object.fromEntries(storage.kept) };
}

describe('what the demo keeps in the browser', () => {
  test('nothing before a press or a key, but it is read back', () => {
    const b = browser();
    b.storage.setItem('candela.language', 'de');
    b.storage.setItem('candela.look', '{}');
    assert.deepEqual([b.kept(), b.storage.getItem('candela.language'), b.told()], [{}, 'de', 0]);
    b.storage.removeItem('candela.language');
    assert.equal(b.storage.getItem('candela.language'), null);
  });

  test('a press alone keeps nothing; the first change after it keeps all', () => {
    const b = browser();
    b.storage.setItem('candela.language', 'de');
    b.press('keydown');
    assert.deepEqual(b.kept(), {});
    b.storage.setItem('candela.demo', '1');
    b.storage.setItem('candela.look', '2');
    assert.deepEqual([b.kept(), b.told()], [{ 'candela.language': 'de', 'candela.demo': '1', 'candela.look': '2' }, 1]);
    b.storage.removeItem('candela.look');
    assert.deepEqual([b.storage.getItem('candela.look'), b.storage.getItem('candela.demo')], [null, '1']);
  });

  test('a press by a script doesn’t count', () => {
    const b = browser();
    b.press('pointerdown', { byScript: true });
    b.storage.setItem('candela.demo', '1');
    assert.deepEqual(b.kept(), {});
  });

  test('what an earlier visit kept is read, stays, and goes with Start over', () => {
    const b = browser([['candela.demo', 'old'], ['theme', 'dark']]);
    assert.equal(b.storage.getItem('candela.demo'), 'old');
    b.storage.setItem('candela.demo', 'new');
    assert.deepEqual([b.storage.getItem('candela.demo'), b.kept()['candela.demo']], ['new', 'old']);
    startOver(/** @type {any} */ (b.storage));
    assert.deepEqual(b.kept(), { theme: 'dark' });
  });

  test('another storage is left alone', () => {
    const b = browser();
    b.other.setItem('x', '1');
    assert.equal(b.other.kept.get('x'), '1');
  });
});
