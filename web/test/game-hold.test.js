import { test } from 'node:test';
import assert from 'node:assert/strict';
import { holdText } from '../js/lib/game-hold.js';

const devices = [
  { id: 'asus_ene_gpu:1', name: 'ROG Strix RTX 3080' },
  { id: 'corsair_dram:2', name: 'Dominator Platinum' },
];

test('the line names the devices and what holds them', () => {
  const hold = { devices: ['asus_ene_gpu:1', 'corsair_dram:2'], holding: false, reason: null };
  assert.equal(holdText(hold, devices, true), 'For ROG Strix RTX 3080 and Dominator Platinum. Not held now.');
  const holding = { ...hold, holding: true, reason: 'Counter-Strike 2 is running' };
  assert.equal(holdText(holding, devices, true), 'Holding ROG Strix RTX 3080 and Dominator Platinum still now: Counter-Strike 2 is running.');
  assert.equal(holdText({ devices: ['corsair_dram:2'] }, devices, false), 'Off: Dominator Platinum keeps moving during games.');
});

test('unknown names fall back to ids; no devices and older services say so', () => {
  assert.equal(holdText({ devices: ['openrgb:9'], holding: true }, [], true), 'Holding openrgb:9 still now: a game runs.');
  assert.match(holdText({ devices: [] }, devices, true) || '', /nothing to hold/);
  assert.equal(holdText(undefined, devices, true), null);
  assert.equal(holdText({ holding: false }, devices, true), null);
});
