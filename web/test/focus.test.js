import { test } from 'node:test';
import assert from 'node:assert/strict';
import { findAgain, placeKey, placeOf } from '../js/lib/focus.js';

/** A tiny element tree: el(tag, attrs, ...children). */
function el(tagName, attrs = {}, ...kids) {
  const node = { tagName, attrs, parentElement: null, getAttribute: (n) => (n in attrs ? attrs[n] : null) };
  for (const k of kids) k.parentElement = node;
  node.kids = kids;
  return node;
}
const all = (root) => root.kids.flatMap((k) => [k, ...all(k)]);

/** A card with two rows of inputs, as the LCD card draws them. */
function card(text0 = 'a') {
  return el('DIV', { 'data-lcd': 'x' },
    el('DIV', { 'data-i': '0' }, el('INPUT', { type: 'text', 'aria-label': `Text ${text0}` }), el('BUTTON', { 'data-role': 'apply' })),
    el('DIV', { 'data-i': '1' }, el('INPUT', { type: 'text', 'aria-label': 'Text b' })));
}

test('a control is found again in a rebuilt copy', () => {
  const root = el('MAIN');
  const before = card();
  before.parentElement = root;
  root.kids = [before];
  const target = before.kids[1].kids[0];
  const place = placeOf(target, all(root), root);
  assert.equal(place.key, 'data-lcd=x/data-i=1#INPUT|text||Text b|');
  const after = card();
  after.parentElement = root;
  root.kids = [after];
  assert.equal(findAgain(all(root), place, root), after.kids[1].kids[0]);
});

test('a stable attribute wins over a label that changed', () => {
  const root = el('MAIN');
  const btn = el('BUTTON', { 'data-role': 'apply', 'aria-label': 'Apply' });
  btn.parentElement = root;
  root.kids = [btn];
  assert.equal(placeKey(btn, root), 'data-role=apply#BUTTON');
  btn.attrs['aria-label'] = 'Applying…';
  assert.equal(placeKey(btn, root), 'data-role=apply#BUTTON');
});

test('twins go by their order; a vanished one falls back to the last', () => {
  const root = el('MAIN', {}, el('INPUT', { type: 'text' }), el('INPUT', { type: 'text' }), el('INPUT', { type: 'text' }));
  const place = placeOf(root.kids[2], all(root), root);
  assert.equal(place.nth, 2);
  const fewer = el('MAIN', {}, el('INPUT', { type: 'text' }), el('INPUT', { type: 'text' }));
  assert.equal(findAgain(all(fewer), place, fewer), fewer.kids[1]);
  assert.equal(findAgain([], place, fewer), null);
});
