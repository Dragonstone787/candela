import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { KINDS } from '../src/logic.js';

const folder = fileURLToPath(new URL('../com.candela.sdPlugin', import.meta.url));
const manifest = JSON.parse(readFileSync(path.join(folder, 'manifest.json'), 'utf8'));

/** The file an image path names (without its extension), if one is there. */
const image = (p, kinds = ['.svg', '.png']) => kinds.map((k) => `${p}${k}`).find((f) => existsSync(path.join(folder, f)));

test('the manifest names the actions the plugin has', () => {
  assert.equal(manifest.UUID, 'com.candela');
  assert.equal(manifest.CodePath, 'bin/plugin.js');
  assert.equal(manifest.SDKVersion, 2);
  assert.match(manifest.Version, /^\d+\.\d+\.\d+\.\d+$/);
  assert.deepEqual(manifest.Actions.map((a) => a.UUID).sort(), Object.keys(KINDS).sort());
  for (const a of manifest.Actions) {
    assert.ok(a.UUID.startsWith(`${manifest.UUID}.`), a.UUID);
    assert.ok(existsSync(path.join(folder, a.PropertyInspectorPath)), a.PropertyInspectorPath);
    // Dials only where the plugin handles them.
    assert.equal(a.Controllers.includes('Encoder'), ['lighting', 'brightness'].includes(KINDS[a.UUID]), a.UUID);
  }
});

test('every image the manifest names is there', () => {
  // The plugin's icon must be a PNG, with a double-size one.
  assert.ok(image(manifest.Icon, ['.png']));
  assert.ok(image(`${manifest.Icon}@2x`, ['.png']));
  assert.ok(image(manifest.CategoryIcon));
  for (const a of manifest.Actions) {
    assert.ok(image(a.Icon), a.Icon);
    for (const s of a.States) assert.ok(image(s.Image), s.Image);
    if (a.Encoder) assert.ok(image(a.Encoder.Icon), a.Encoder.Icon);
  }
});
