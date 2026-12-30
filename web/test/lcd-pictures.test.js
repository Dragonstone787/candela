import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  ALBUM_ART, addPicture, convertSize, fmtSize, isPicture, nameOf, PLACES, pictureText, picturesOf, placeOf, setBackground, uploadPlan,
} from '../js/lib/lcd-pictures.js';

test('picture elements sit in named places, or where the JSON says', () => {
  for (const p of PLACES) assert.equal(placeOf(p.rect), p.id);
  assert.equal(placeOf([0.2501, 0.25, 0.5, 0.4999]), 'middle', 'rounding in saved JSON still matches');
  assert.equal(placeOf([0.1, 0.1, 0.3, 0.3]), 'custom');
  assert.equal(placeOf(undefined), 'custom');
  assert.equal(placeOf([0, 0, 1]), 'custom');
});

test('a picture goes behind the dashboard or under its values', () => {
  const layout = { background: { type: 'solid', color: '#000000' }, elements: [{ type: 'ring', value: 'cpu.temp' }] };
  setBackground(layout, 'abc');
  assert.deepEqual(layout.background, { type: 'image', image: 'abc', fit: 'cover', dim: 0 });
  layout.background.fit = 'contain';
  layout.background.dim = 0.4;
  setBackground(layout, ALBUM_ART);
  assert.deepEqual(layout.background, { type: 'image', image: ALBUM_ART, fit: 'contain', dim: 0.4 }, 'another picture keeps the fit and darkening');

  assert.equal(addPicture(layout, 'def'), 0);
  assert.deepEqual(layout.elements[0], { type: 'image', image: 'def', rect: [0.25, 0.25, 0.5, 0.5], fit: 'contain', opacity: 1 });
  assert.equal(layout.elements[1].type, 'ring', 'values draw over the picture');
  addPicture(layout, 'abc', 'whole');
  assert.deepEqual(layout.elements[0].rect, [0, 0, 1, 1]);
  layout.elements[0].rect[0] = 0.5;
  assert.equal(PLACES[0].rect[0], 0, 'the places are copied, never shared');

  assert.deepEqual(picturesOf(layout), [ALBUM_ART, 'abc', 'def']);
  assert.deepEqual(picturesOf({}), []);
  const fresh = {};
  addPicture(fresh, 'x');
  assert.equal(fresh.elements.length, 1);
  assert.ok(isPicture(fresh.elements[0]));
  assert.ok(!isPicture({ type: 'image' }));
});

test('kept pictures read plainly', () => {
  assert.equal(pictureText({ width: 480, height: 480, format: 'gif', frames: 24, duration_ms: 2400 }), '480×480, GIF, 2.4 s');
  assert.equal(pictureText({ width: 1920, height: 1080, format: 'jpeg', frames: 1, duration_ms: 0 }), '1920×1080, JPEG');
  assert.equal(pictureText({ width: 64, height: 64, format: 'gif', frames: 300, duration_ms: 30000 }), '64×64, GIF, 30 s');
  assert.equal(pictureText(null), '');
  assert.equal(fmtSize(512), '512 bytes');
  assert.equal(fmtSize(820 * 1024), '820 KB');
  assert.equal(fmtSize(4.2 * 1024 * 1024), '4.2 MB');
  assert.equal(fmtSize(512 << 20), '512 MB', 'the limits read as round numbers');
});

test('uploads are sent as they are, turned into PNG, or refused', () => {
  assert.equal(uploadPlan({ type: 'image/png', name: 'a.png' }), 'send');
  assert.equal(uploadPlan({ type: 'image/jpeg', name: 'a.jpg' }), 'send');
  assert.equal(uploadPlan({ type: 'image/gif', name: 'a.gif' }), 'send');
  assert.equal(uploadPlan({ type: '', name: 'photo.JPEG' }), 'send', 'no type: the extension tells');
  assert.equal(uploadPlan({ type: 'image/webp', name: 'a.webp' }), 'convert');
  assert.equal(uploadPlan({ type: 'image/bmp', name: 'a.bmp' }), 'convert');
  assert.equal(uploadPlan({ type: '', name: 'a.avif' }), 'convert');
  assert.equal(uploadPlan({ type: 'video/mp4', name: 'clip.mp4' }), 'refuse');
  assert.equal(uploadPlan({ type: 'text/plain', name: 'a.png.txt' }), 'refuse');
  assert.equal(uploadPlan({}), 'refuse');
  assert.deepEqual(convertSize(5120, 2880), [2560, 1440]);
  assert.deepEqual(convertSize(300, 200), [300, 200], 'small pictures keep their size');
  assert.deepEqual(convertSize(10000, 1), [2560, 1]);
});

test('names come from the file name', () => {
  assert.equal(nameOf('C:\\Users\\me\\Pictures\\Neon cat.gif'), 'Neon cat');
  assert.equal(nameOf('/home/me/wave.webp'), 'wave');
  assert.equal(nameOf('archive.tar'), 'archive.tar');
  assert.equal(nameOf('.png'), 'Picture');
  assert.equal(nameOf(''), 'Picture');
  assert.equal(nameOf('x'.repeat(150) + '.png').length, 100);
});
