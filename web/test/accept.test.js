import { test } from 'node:test';
import assert from 'node:assert/strict';
import { acceptText, fileFits, parseAccept, typeFits } from '../js/lib/accept.js';

test('a file fits the accept list by its extension or its type', () => {
  const themes = parseAccept('.json, .VSIX');
  assert.deepEqual(themes, ['.json', '.vsix']);
  assert.ok(fileFits({ name: 'Nord.json', type: 'application/json' }, themes));
  assert.ok(fileFits({ name: 'nord-1.2.VSIX', type: '' }, themes), 'case does not matter');
  assert.ok(!fileFits({ name: 'photo.png', type: 'image/png' }, themes));
  assert.ok(!fileFits({ name: 'json', type: '' }, themes), 'a name without the dot is no .json');

  const images = parseAccept('image/*');
  assert.ok(fileFits({ name: 'a.webp', type: 'image/webp' }, images));
  assert.ok(!fileFits({ name: 'a.webp', type: '' }, images), 'no type, no match for a type rule');
  assert.ok(fileFits({ name: 'x.bin', type: 'application/octet-stream' }, parseAccept('')), 'no list takes anything');
});

test('while dragging, the type alone tells a wrong file when it can', () => {
  const themes = parseAccept('.json,.vsix');
  assert.equal(typeFits('application/json', themes), true);
  assert.equal(typeFits('image/png', themes), false, 'a .vsix is never an image');
  assert.equal(typeFits('application/octet-stream', themes), null, 'but it may come as any application type');
  assert.equal(typeFits('text/markdown', parseAccept('.md')), null, 'an extension of no known type could be any');
  assert.equal(typeFits('image/png', parseAccept('.json')), false);
  assert.equal(typeFits('', parseAccept('.json')), null, 'no type: tell at the drop');
  assert.equal(typeFits('image/jpeg', parseAccept('image/*')), true);
  assert.equal(typeFits('text/plain', parseAccept('image/*,.json')), false);
});

test('the accept list in words, for messages', () => {
  assert.equal(acceptText(parseAccept('.json,.vsix')), '.json or .vsix');
  assert.equal(acceptText(parseAccept('.png, .jpg, .webp')), '.png, .jpg or .webp');
  assert.equal(acceptText(parseAccept('image/*')), 'image');
  assert.equal(acceptText(parseAccept('application/json')), 'application/json');
  assert.equal(acceptText([]), '');
});
