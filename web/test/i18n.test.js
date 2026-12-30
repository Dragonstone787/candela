// The words of the website (js/lib/i18n.js): each page's English messages, its
// t(), plural forms, and the groundwork for a translation.
import { afterEach, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  LANGUAGES, catalogue, format, formatDate, formatList, formatNumber, language, messages, pickLanguage, packageText, served, setLanguage, setMakersWords,
  writable,
} from '../js/lib/i18n.js';
import { sensorName } from '../js/lib/reading-names.js';

afterEach(() => setLanguage('en'));

const t = messages('test-page', {
  title: 'Cooling',
  hello: 'Hello, {name}.',
  fans: { one: '{n} fan', other: '{n} fans' },
  left: { other: '{n} left' },
});

test('format fills the placeholders it has values for, and leaves the rest', () => {
  assert.equal(format('{a} and {b}', { a: 1 }), '1 and {b}');
  assert.equal(format('no values {x}'), 'no values {x}');
  assert.equal(format('{toString}', {}), '{toString}', 'no inherited names');
});

test('t() gives the English message, with its values', () => {
  assert.equal(t('title'), 'Cooling');
  assert.equal(t('hello', { name: 'Ada' }), 'Hello, Ada.');
  assert.equal(t(/** @type {any} */ ('nothing such')), 'nothing such', 'a missing key shows itself');
});

test('plural forms follow the number n; other is the fallback', () => {
  assert.equal(t('fans', { n: 1 }), '1 fan');
  assert.equal(t('fans', { n: 0 }), '0 fans');
  assert.equal(t('fans', { n: 3 }), '3 fans');
  assert.equal(t('fans'), '{n} fans', 'no n: the other form');
  assert.equal(t('left', { n: 1 }), '1 left', 'a missing form falls back to other');
});

test('a language set with its messages wins, key by key; the rest stays English', () => {
  setLanguage('de', { 'test-page': { title: 'Kühlung', fans: { one: '{n} Lüfter', other: '{n} Lüfter' } } });
  assert.equal(t('title'), 'Kühlung');
  assert.equal(t('fans', { n: 2 }), '2 Lüfter');
  assert.equal(t('hello', { name: 'Ada' }), 'Hello, Ada.');
  setLanguage('en');
  assert.equal(t('title'), 'Cooling');
});

test('the catalogue lists every scope’s English messages: what a translation starts from', () => {
  const all = catalogue();
  assert.equal(all['test-page'].title, 'Cooling');
  assert.deepEqual(all['test-page'].fans, { one: '{n} fan', other: '{n} fans' });
});

test('none is exactly 0, in any language; then the plural forms', () => {
  const m = messages('test-none', { notify: { none: 'No alert notifies.', one: 'One alert notifies.', other: '{n} alerts notify.' } });
  assert.equal(m('notify', { n: 0 }), 'No alert notifies.');
  assert.equal(m('notify', { n: 1 }), 'One alert notifies.');
  assert.equal(m('notify', { n: 4 }), '4 alerts notify.');
  setLanguage('de', { 'test-none': { notify: { one: 'Ein Alarm meldet sich.', other: '{n} Alarme melden sich.' } } });
  assert.equal(m('notify', { n: 0 }), '0 Alarme melden sich.', 'a translation without none: its plural form');
});

test('the language shown: the setting when the website has it, else the browser’s, else English', () => {
  assert.equal(pickLanguage('fr', ['de-DE']), 'fr');
  assert.equal(pickLanguage('', ['de-AT', 'fr']), 'de');
  assert.equal(pickLanguage('', ['pt-PT']), 'pt-BR');
  assert.equal(pickLanguage('', ['pt-br']), 'pt-BR');
  assert.equal(pickLanguage('', ['ja', 'es-MX']), 'es');
  assert.equal(pickLanguage('', ['ja']), 'en');
  assert.equal(pickLanguage('xx', []), 'en');
  assert.ok(LANGUAGES.every((l) => l.id === 'en' || l.machine), 'every translation so far is made with AI');
});

test('numbers, dates and lists in the language on show', () => {
  assert.equal(formatNumber(1234.5), '1,234.5');
  const day = new Date(2026, 11, 24);
  const as = (/** @type {string[]} */ languages) => {
    Object.defineProperty(globalThis, 'navigator', { value: { languages }, configurable: true });
    return formatDate(day, { dateStyle: 'medium' });
  };
  assert.deepEqual([as(['en-US']), as(['fr', 'en-GB']), as(['fr'])], ['Dec 24, 2026', '24 Dec 2026', 'Dec 24, 2026'], 'in the browser’s region');
  assert.deepEqual([as(['en-US@posix']), as(['en-GB@euro']), as(['en_US', 'en-GB']), as([])], ['Dec 24, 2026', '24 Dec 2026', '24 Dec 2026', 'Dec 24, 2026'],
    'Chromium’s language on a Linux without one, and others Intl doesn’t take');
  assert.deepEqual(['en-US@posix', 'de-DE', 'pt-br', 'en_US', ''].map(writable), ['en-US', 'de-DE', 'pt-BR', '', '']);
  assert.equal(formatList(['a', 'b', 'c']), 'a, b, and c');
  setLanguage('de');
  assert.equal(formatNumber(1234.5), '1.234,5');
  assert.equal(formatList(['a', 'b', 'c']), 'a, b und c');
  assert.equal(formatDate(new Date(2026, 11, 19), { day: 'numeric', month: 'long' }), '19. Dezember');
  assert.equal(language(), 'de');
});

test('index.html’s words for a start that lost a file: every language the website has, its button as the page’s, the language picked as here', async () => {
  const page = readFileSync(new URL('../index.html', import.meta.url), 'utf8');
  const script = page.split('<script>').map((s) => s.split('</script>')[0]).find((s) => s.includes('candela.reloads'));
  assert.ok(script, 'the start’s inline script');
  const words = new Function(`return ${/const words = (\{[\s\S]*?\n {6}\});/.exec(script)?.[1]};`)();
  assert.deepEqual(Object.keys(words), LANGUAGES.map((l) => l.id));
  assert.deepEqual(words.en, ['Candela’s page couldn’t be loaded', 'Load again']);
  for (const { id } of LANGUAGES.filter((l) => l.id !== 'en')) {
    const shell = (await import(`../js/i18n/${id}/shell.js`)).default['shell.core'];
    assert.equal(words[id][1], shell.loadAgain, `${id}: the button as the page’s Load again`);
    assert.ok(words[id][0].length > 0 && words[id][0] !== words.en[0], id);
  }
  // How it picks the language, as js/language.js does (pickLanguage).
  const pick = new Function('ids', 'choice', 'navigator', `return ${/const lang = ([\s\S]*?);\n/.exec(script)?.[1]};`);
  const ids = Object.keys(words);
  for (const [choice, languages] of /** @type {[string, string[]][]} */ ([
    ['', ['de-DE', 'en']], ['', ['pt-PT']], ['', ['pt-br']], ['fr', ['de']], ['xx', ['es-MX', 'de']], ['', []], ['', ['ja', 'fr-CA']], ['', ['en-GB', 'de']],
  ])) {
    assert.equal(pick(ids, choice, { languages }), pickLanguage(choice, languages), `${choice} ${languages}`);
  }
});

test('a package’s words count for what its devices say and on its own page, and never for Candela’s own sentences', () => {
  setLanguage('de', { 'drivers.options': { Speed: 'Tempo', Chipset: 'Chipset' }, 'service.said': {}, 'shell.readingNames': { speed: 'Drehzahl: {why}' } });
  setMakersWords({ devices: { Gone: 'weg' } });
  setMakersWords({ devices: { Speed: 'anders', Chipset: 'anders', 'Fill the loop': 'Kreislauf füllen', Loop: 'Kreislauf' }, packages: { example: { Speed: 'Fahrt', 'Strip {n}': 'Streifen {n}' } } });
  assert.equal(served('drivers.options', 'Speed'), 'Tempo', 'Candela’s own comes first');
  assert.equal(served('drivers.options', 'Chipset'), 'Chipset', 'also where it says the same as the English');
  assert.equal(served('drivers.options', 'Gone'), 'Gone', 'a package that isn’t there any more');
  assert.equal(served('drivers.options', 'Fill the loop'), 'Kreislauf füllen');
  assert.equal(served('readings.sensors', 'Fill the loop'), 'Kreislauf füllen');
  assert.equal(served('service.said', 'Fill the loop'), 'Fill the loop');
  assert.equal(served('drivers.options', 'toString'), 'toString');
  assert.equal(sensorName('Loop'), 'Kreislauf');
  assert.equal(sensorName('Loop speed'), 'Drehzahl: Loop', 'a part of a name isn’t its device’s word');
  assert.deepEqual([packageText('example', 'Speed'), packageText('example', 'Strip 2'), packageText('other', 'Speed')], ['Fahrt', 'Streifen 2', 'Speed']);
  const long = '{n}.{n}.{n}.{n}!';
  setMakersWords({ packages: { example: { 'Takes {n} of {n}.': '{n}, {n} genommen', [long]: long } } });
  assert.deepEqual(['Takes 1.5 of 1,950.', 'Takes 1.. of 2.', `${'1.1'.repeat(200_000)}?`].map((text) => packageText('example', text).slice(0, 20)), ['1.5, 1,950 genommen', 'Takes 1.. of 2.', '1.11.11.11.11.11.11.']);
  setLanguage('en');
  setMakersWords({});
});
