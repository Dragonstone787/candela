// Lighting in the accent colour (js/lib/accent.js) against the engine's worked
// examples: every effect of the catalogue in three accents, as
// crates/candela-core/src/accent.rs draws it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { accentKey, inAccent, inAlbum, shownEffect } from '../js/lib/accent.js';

/** @type {{ accent: string, takes: boolean, effect: any, out: any }[]} */
const examples = JSON.parse(readFileSync(new URL('./fixtures/accent-effects.json', import.meta.url), 'utf8'));

/** The positions of a palette's stops to 4 decimals: the engine's are 32-bit. @param {any} effect */
const rounded = (effect) => (Array.isArray(effect.palette)
  ? { ...effect, palette: effect.palette.map((/** @type {any} */ s) => ({ pos: Math.round(s.pos * 1e4) / 1e4, color: s.color })) } : effect);

test('each effect has the colours the engine gives it in the accent', () => {
  assert.ok(examples.length > 30);
  for (const { accent, takes, effect, out } of examples) {
    assert.equal(!!accentKey(effect), takes, effect.type);
    const before = structuredClone(effect);
    assert.deepEqual(rounded(inAccent(effect, accent)), rounded(out), `${effect.type} in ${accent}`);
    assert.deepEqual(effect, before, 'the effect itself stays');
    // Only the setting it stands in for changes: that one's field gives way on the page.
    const changed = Object.keys(out).filter((k) => JSON.stringify(out[k]) !== JSON.stringify(effect[k]));
    assert.ok(changed.every((k) => k === accentKey(effect)), `${effect.type}: ${changed}`);
  }
});

test('each effect has the colours the engine gives it from an album cover', () => {
  /** @type {{ album: string[], effect: any, out: any }[]} */
  const all = JSON.parse(readFileSync(new URL('./fixtures/album-effects.json', import.meta.url), 'utf8'));
  assert.ok(all.length > 30);
  for (const { album, effect, out } of all) {
    const before = structuredClone(effect);
    assert.deepEqual(rounded(inAlbum(effect, album)), rounded(out), `${effect.type} in ${album}`);
    assert.deepEqual(effect, before, 'the effect itself stays');
  }
  // The song's before the accent's; the accent's, then the layer's own, without one.
  const effect = { type: 'solid', color: '#ff0000' };
  assert.equal(shownEffect({ effect, accent: true, album: true }, '#0a84ff', ['#00ff00', '#ffffff']).color, '#00ff00');
  assert.equal(shownEffect({ effect, accent: true, album: true }, '#0a84ff', []).color, '#0a84ff');
  assert.equal(shownEffect({ effect, album: true }, '#0a84ff', []), effect);
  assert.equal(shownEffect({ effect }, '#0a84ff', ['#00ff00']), effect);
});

test('a layer shows its own colours with the switch off, without an accent, and in an effect that has none', () => {
  const effect = { type: 'solid', color: '#ff0000' };
  assert.deepEqual(shownEffect({ effect, accent: true }, '#0a84ff'), { type: 'solid', color: '#0a84ff' });
  assert.equal(shownEffect({ effect }, '#0a84ff'), effect);
  assert.equal(shownEffect({ effect, accent: false }, '#0a84ff'), effect);
  assert.equal(shownEffect({ effect, accent: true }, null), effect);
  const cycle = { type: 'spectrum_cycle' };
  assert.equal(shownEffect({ effect: cycle, accent: true }, '#0a84ff'), cycle);
  // An effect of a newer service, or none at all.
  assert.equal(accentKey({ type: 'aurora', palette: 'rainbow' }), null);
  assert.equal(accentKey(undefined), null);
  assert.equal(shownEffect(null, '#0a84ff'), undefined);
});
