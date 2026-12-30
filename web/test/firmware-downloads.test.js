// The panel firmware dialogs' downloads (lib/firmware-downloads.js): what a
// download contacts, how far it is, why it failed, and which panel is the
// Glacial's (never offered a firmware).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  contactsText, isGlacialPanel, problemTitle, progressOf, sizeText, versionText,
} from '../js/lib/firmware-downloads.js';

test('what a download contacts, in one line', () => {
  assert.equal(contactsText(['dlcdnets.asus.com']), 'Contacts dlcdnets.asus.com.');
  assert.equal(
    contactsText(['api.github.com', 'github.com', 'objects.githubusercontent.com', 'release-assets.githubusercontent.com']),
    'Contacts api.github.com, github.com and GitHub’s download servers.',
  );
  assert.equal(contactsText([]), '');
  assert.equal(contactsText(undefined), '');
});

test('how far a download is: a bar that fills once the size is known', () => {
  assert.deepEqual(progressOf({ stage: 'asking', received: 0, total: null }), { label: 'Asking GitHub for the latest release', value: null, max: 1, detail: '' });
  assert.deepEqual(progressOf({ stage: 'downloading', received: 9_900_000, total: 19_795_591 }), { label: 'Downloading', value: 9_900_000, max: 19_795_591, detail: '9.9 MB of 19.8 MB' });
  assert.equal(progressOf({ stage: 'checking', received: 1_111_041, total: 1_111_041 }).label, 'Checking the download');
  assert.equal(progressOf({ stage: 'patching', received: 0, total: 8_384_512 }).label, 'Patching with X870E-LCD-Tool');
  assert.equal(progressOf({ stage: 'verifying', received: 8_384_512, total: 8_384_512 }).label, 'Checking the patched file');
  assert.equal(sizeText(512_000), '512 kB');
  assert.equal(sizeText(1_111_041), '1.1 MB');
});

test('why a download failed, in plain words', () => {
  assert.match(problemTitle('offline'), /no connection/);
  assert.match(problemTitle('mismatch'), /deleted and nothing was flashed/);
  assert.match(problemTitle('no_asset'), /for this PC/);
  assert.match(problemTitle('refused'), /unexpected server/);
  assert.match(problemTitle('no_patcher'), /can’t make the streaming firmware/);
  assert.match(problemTitle('patcher'), /nothing was flashed/);
  assert.equal(problemTitle('anything'), 'Not downloaded.');
});

test('a release’s version, with test builds marked', () => {
  assert.equal(versionText({ version: 'v0.1.1-RC2', prerelease: true }), 'v0.1.1-RC2 (pre-release)');
  assert.equal(versionText({ version: '0109', prerelease: false }), '0109');
  assert.equal(versionText({}), '');
});

test('only the Glacial’s panel is taken for the Glacial’s', () => {
  assert.equal(isGlacialPanel({ id: 'asus_rog_lcd:0b05:1d93:SER1', info: { driver: 'asus_rog_lcd' } }), true);
  assert.equal(isGlacialPanel({ id: 'asus_rog_lcd:0b05:1c83:SER1', info: { driver: 'asus_rog_lcd' } }), false);
  assert.equal(isGlacialPanel({ id: 'virtual_lcd:motherboard' }), false);
  assert.equal(isGlacialPanel(null), false);
});
