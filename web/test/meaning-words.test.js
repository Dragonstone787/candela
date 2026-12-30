// Translations that once said something else than the English, mostly on the tuning pages: the
// wording that turned the meaning round must not come back.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

/** A catalogue under js/i18n/, or with ../ a page's own English. */
const read = (/** @type {string} */ path) => readFileSync(new URL(`../js/i18n/${path}`, import.meta.url), 'utf8');

/** [file, wording, what it says instead of the English] */
const WRONG = [
  // Values from before that couldn't be put back are not "reset": the card isn't at stock then.
  ['de/performance.js', /konnten (noch )?nicht zurückgesetzt/, 'reset, for put back'],
  ['de/profiles.js', /Nicht zurückgesetzt/, 'reset, for put back'],
  ['de/devices.js', /konnte nicht zurückgesetzt/, 'reset, for set back'],
  ['de/performance.js', /goingBack: 'Wird zurückgesetzt/, 'reset, for going back to the values from before'],
  // Values on trial are taken away unless kept; they don't come back.
  ['fr/performance.js', /[Cc]es valeurs reviennent/, 'come back, for are undone'],
  ['pt-BR/performance.js', /[Ee]stes valores voltam/, 'come back, for are undone'],
  ['es/performance.js', /[Ee]stos valores vuelven/, 'come back, for are undone'],
  ['de/performance.js', /Diese Werte gehen/, 'decline, for are undone'],
  ['de/performance.js', /geht von selbst zurück/, 'goes back, for is undone'],
  ['fr/performance.js', /revient en arrière de lui-même/, 'goes back, for is undone'],
  ['es/performance.js', /vuelve atrás solo/, 'goes back, for is undone'],
  ['pt-BR/performance.js', /(não mantém a tempo|ou ela) volta sozinha/, 'goes back, for is undone'],
  // A quick search's result is less certain, not less safe.
  ['de/performance.js', /weniger sicher/, 'less safe'],
  ['de/service.js', /weniger sicher/, 'less safe'],
  ['fr/service.js', /moins sûr/, 'less safe'],
  ['es/service.js', /menos seguro/, 'less safe'],
  // A theme is not a topic.
  ['de/screens.js', /\bThem(a|as|en)\b/, 'topic, for theme'],
  ['de/lighting.js', /\bThem(a|as|en)\b/, 'topic, for theme'],
  ['de/screens.js', /theme(N)?: 'Design|in diesem Design/, 'the Design editor, for theme'],
  // "Its card" on the page, not the graphics card.
  ['de/devices.js', /auf seiner Karte aus/, 'the graphics card'],
  ['fr/devices.js', /sur sa carte/, 'the graphics card'],
  ['es/devices.js', /en su tarjeta/, 'the graphics card'],
  ['pt-BR/devices.js', /no cartão dele/, 'the graphics card'],
  // Pairing keeps every other computer out, so 127.0.0.1 isn't the only safe address.
  ['../pages/settings/general.js', /unless every machine on your network/, 'only 127.0.0.1 is safe'],
  ['de/settings.js', /außer jeder Rechner in deinem Netzwerk/, 'only 127.0.0.1 is safe'],
  ['fr/settings.js', /sauf si chaque machine de votre réseau/, 'only 127.0.0.1 is safe'],
  ['es/settings.js', /salvo que cualquier equipo de tu red/, 'only 127.0.0.1 is safe'],
  ['pt-BR/settings.js', /a menos que qualquer máquina da sua rede/, 'only 127.0.0.1 is safe'],
  // The on-screen display has one name, the menu's.
  ['es/osd.js', /[Pp]antalla informativa/, 'another name for the overlay'],
  ['es/screens.js', /indicador en pantalla/, 'another name for the overlay'],
  ['pt-BR/osd.js', /[Ee]xibição na tela/, 'another name for the overlay'],
  ['pt-BR/screens.js', /overlay na tela/, 'another name for the overlay'],
  // Design stands above Pictures, and a phone shows the picture on top.
  ['../editors/lcd-pictures.js', /the layout below/, 'below, for above'],
  ['../pages/screens.js', /picture on the left/, 'left, for on top on a phone'],
];

test('no translation says the opposite of the English where one once did', () => {
  for (const [file, wording, what] of WRONG) {
    const at = /** @type {RegExp} */ (wording).exec(read(/** @type {string} */ (file)));
    assert.equal(at, null, `${file} says “${at?.[0]}” (${what})`);
  }
});
