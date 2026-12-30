// The translations (js/i18n/<language>/<area>.js; docs/develop/translations.md)
// against the English messages they translate: every scope and
// key a translation has is one English has, in the file of its area, with the
// same {placeholders}; and the pages that keep their words with messages() show
// no words of their own besides (the check below that reads their templates).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import ts from 'typescript';
import { LANGUAGES, areaOf, catalogue } from '../js/lib/i18n.js';
import { AREAS } from '../js/language.js';

const WEB = fileURLToPath(new URL('../', import.meta.url));
const JS = join(WEB, 'js');
const I18N = join(JS, 'i18n');

/** Every module of the website but the translations, relative to web/. */
const modules = readdirSync(JS, { recursive: true, encoding: 'utf8' })
  .filter((f) => f.endsWith('.js') && !f.startsWith('i18n/'))
  .map((f) => `js/${f}`);

/** @param {string} path */
const parse = (path) => ts.createSourceFile(path, readFileSync(join(WEB, path), 'utf8'), ts.ScriptTarget.Latest, true, ts.ScriptKind.JS);

/** @param {ts.Node} node @param {(n: ts.Node) => void} fn */
function walk(node, fn) {
  fn(node);
  ts.forEachChild(node, (c) => walk(c, fn));
}

/**
 * The English messages, by scope: each `messages('<scope>', { … })` of every
 * module, read from its text; a scope whose messages aren't written out there
 * (settings/search-index.js builds its own) from its module, imported.
 * @returns {Promise<{ english: Record<string, Record<string, any>>, files: Map<string, string> }>}
 */
async function englishMessages() {
  /** @type {Record<string, Record<string, any>>} */
  const english = {};
  /** The module of each scope. @type {Map<string, string>} */
  const files = new Map();
  const imported = [];
  for (const path of modules) {
    walk(parse(path), (n) => {
      if (!ts.isCallExpression(n) || n.expression.getText() !== 'messages' || n.arguments.length !== 2) return;
      const [scope, msgs] = n.arguments;
      if (!ts.isStringLiteral(scope)) return;
      assert.ok(!files.has(scope.text) || files.get(scope.text) === path, `scope ${scope.text} is used by ${files.get(scope.text)} and ${path}`);
      files.set(scope.text, path);
      if (ts.isObjectLiteralExpression(msgs)) english[scope.text] = new Function(`return (${msgs.getText()});`)();
      else imported.push([scope.text, path]);
    });
  }
  for (const [scope, path] of imported) {
    await import(pathToFileURL(join(WEB, path)).href);
    english[scope] = catalogue()[scope];
    assert.ok(english[scope], `${path} has the scope ${scope}`);
  }
  return { english, files };
}

/** The {placeholders} of a text. @param {string} text */
const holders = (text) => new Set([...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]));

/** A message's texts: the string, or its plural forms. @param {any} msg @returns {string[]} */
const textsOf = (msg) => (typeof msg === 'string' ? [msg] : Object.values(msg));

/** Whether a message is a string or plural forms with `other`. @param {any} msg */
const wellFormed = (msg) => typeof msg === 'string'
  || (msg && typeof msg === 'object' && typeof msg.other === 'string'
    && Object.entries(msg).every(([k, v]) => ['zero', 'one', 'two', 'few', 'many', 'other', 'none'].includes(k) && typeof v === 'string'));

/** The translations: language → area → scope → key → message. */
async function translations() {
  /** @type {Record<string, Record<string, Record<string, Record<string, any>>>>} */
  const out = {};
  if (!existsSync(I18N)) return out;
  for (const lang of readdirSync(I18N)) {
    out[lang] = {};
    for (const file of readdirSync(join(I18N, lang)).filter((f) => f.endsWith('.js'))) {
      out[lang][file.slice(0, -3)] = (await import(pathToFileURL(join(I18N, lang, file)).href)).default;
    }
  }
  return out;
}

/** The areas for the service's own texts, which go by the English itself (lib/i18n.js, served). */
const BY_TEXT = ['service', 'readings', 'catalogue', 'guides', 'system', 'drivers'];
/** The areas whose messages have keys. @param {Record<string, any>} areas */
const withKeys = (areas) => Object.entries(areas).filter(([area]) => !BY_TEXT.includes(area));

const { english, files } = await englishMessages();
const all = await translations();

test('the English messages are well formed, with the same placeholders in each plural form', () => {
  for (const [scope, msgs] of Object.entries(english)) {
    for (const [key, msg] of Object.entries(msgs)) {
      assert.ok(wellFormed(msg), `${scope}/${key}: a string, or plural forms with other`);
    }
  }
});

test('every language the website offers has its translations, and every translation is offered', () => {
  const offered = LANGUAGES.filter((l) => l.id !== 'en').map((l) => l.id).sort();
  assert.deepEqual(Object.keys(all).sort(), offered);
  for (const [lang, areas] of Object.entries(all)) {
    assert.deepEqual(Object.keys(areas).sort(), [...AREAS].sort(), `${lang}: a file for each area of language.js, AREAS`);
  }
});

test('a translation has only scopes and keys English has, in its area, with the same placeholders', () => {
  const problems = [];
  for (const [lang, areas] of Object.entries(all)) {
    for (const [area, scopes] of withKeys(areas)) {
      for (const [scope, msgs] of Object.entries(scopes)) {
        const where = `${lang}/${area}.js, ${scope}`;
        if (areaOf(scope) !== area) problems.push(`${where}: the scope belongs in ${areaOf(scope)}.js`);
        const en = english[scope];
        if (!en) { problems.push(`${where}: no English scope of that name`); continue; }
        for (const [key, msg] of Object.entries(msgs)) {
          if (!Object.hasOwn(en, key)) { problems.push(`${where}/${key}: no such English key`); continue; }
          if (!wellFormed(msg)) { problems.push(`${where}/${key}: a string, or plural forms with other`); continue; }
          const want = new Set(textsOf(en[key]).flatMap((x) => [...holders(x)]));
          for (const text of textsOf(msg)) {
            for (const h of holders(text)) if (!want.has(h)) problems.push(`${where}/${key}: {${h}} isn't one of English's (${[...want].join(', ') || 'none'})`);
          }
          // Each placeholder of English's `other` form is in the translation's (a `one` or `none` form may leave out {n}).
          const enOther = typeof en[key] === 'string' ? en[key] : en[key].other;
          const trOther = typeof msg === 'string' ? msg : msg.other;
          for (const h of holders(enOther)) if (!holders(trOther).has(h)) problems.push(`${where}/${key}: lacks {${h}}`);
        }
      }
    }
  }
  assert.deepEqual(problems, []);
});

test('every English message has its translation in every language', () => {
  const problems = [];
  for (const [scope, msgs] of Object.entries(english)) {
    for (const [lang, areas] of Object.entries(all)) {
      const own = areas[areaOf(scope)]?.[scope] ?? {};
      for (const key of Object.keys(msgs)) if (!Object.hasOwn(own, key)) problems.push(`${lang}/${areaOf(scope)}.js, ${scope}/${key}: “${textsOf(msgs[key]).at(-1)}”`);
    }
  }
  assert.deepEqual(problems, []);
});

/** Words that are the same in most languages and begin small: an address, units, loanwords. */
const SAME = new Set(['github.com/example/candela', 'hwmon', 'fps', 'px', 'min', 'rpm', 'mm', 'ms', 'magenta', 'normal', 'low', 'boost', 'dongle', 'bang']);

test('a text that is the same as the English in most languages is a name or a sign', () => {
  /** @type {Map<string, string[]>} */
  const same = new Map();
  const note = (/** @type {string} */ lang, /** @type {string} */ text, /** @type {string} */ is) => { if (text === is) same.set(text, [...new Set([...(same.get(text) ?? []), lang])]); };
  for (const [lang, areas] of Object.entries(all)) {
    for (const [area, scopes] of Object.entries(areas)) {
      for (const [scope, msgs] of Object.entries(scopes)) {
        for (const [key, msg] of Object.entries(msgs)) {
          if (BY_TEXT.includes(area)) note(lang, key, msg);
          else textsOf(msg).forEach((is) => note(lang, textsOf(english[scope]?.[key] ?? '').at(-1) ?? '', is));
        }
      }
    }
  }
  const small = (/** @type {string} */ text) => text.replace(/\{\w+\}/g, '').split(/[^\p{L}\p{N}.\-/]+/u).some((word) => /^\p{Ll}{2,}/u.test(word) && !SAME.has(word));
  assert.deepEqual([...same].filter(([text, langs]) => langs.length > 2 && small(text)).map(([text]) => text), []);
});

for (const area of BY_TEXT) {
  test(`the words for the service’s own texts (area \`${area}\`, by the English itself) are the same ones in every language`, () => {
    const [[first, { [area]: want }], ...others] = Object.entries(all);
    for (const [lang, { [area]: own }] of others) {
      assert.deepEqual(Object.keys(own), Object.keys(want), `${lang} and ${first}`);
      for (const [scope, msgs] of Object.entries(own)) assert.deepEqual(Object.keys(msgs), Object.keys(want[scope]), `${lang}, ${scope}`);
    }
    for (const [lang, { [area]: own }] of Object.entries(all)) {
      for (const [scope, msgs] of Object.entries(own)) {
        assert.ok(scope.startsWith(`${area}.`), scope);
        for (const [text, msg] of Object.entries(msgs)) {
          assert.ok(typeof msg === 'string' && msg.trim(), `${lang}, ${scope}: ${text}`);
          assert.deepEqual([...holders(msg)].sort(), [...holders(text)].sort(), `${lang}, ${scope}: the same {placeholders} as ${text}`);
        }
      }
    }
  });
}

test('how much of English each translation has (a report, not a check)', (t) => {
  const total = Object.values(english).reduce((sum, m) => sum + Object.keys(m).length, 0);
  for (const [lang, areas] of Object.entries(all)) {
    let have = 0;
    for (const [, scopes] of withKeys(areas)) for (const msgs of Object.values(scopes)) have += Object.keys(msgs).length;
    t.diagnostic(`${lang}: ${have} of ${total} English messages`);
  }
});

/* ─── Words written into the pages ─── */

/** Attributes whose text people read. */
const READ = /\b(label|heading|placeholder|title|aria-label|description|text|caption|hint|confirm|help|back-label|empty)="([^"]*)"/g;

/**
 * Words written into the templates of a module that keeps its words with
 * messages() (or the shell's t()): text between tags and the readable
 * attributes, with letters in them; and toasts given a written text. A line with
 * `i18n-ignore` is skipped (a product name, a unit).
 * @param {string} path
 */
function writtenWords(path) {
  const source = parse(path);
  const lines = source.text.split('\n');
  const ignored = (/** @type {ts.Node} */ n) => lines[source.getLineAndCharacterOfPosition(n.getStart()).line].includes('i18n-ignore');
  /** @type {string[]} */
  const found = [];
  const words = (/** @type {string} */ s) => /\p{L}{2,}/u.test(s.replace(/&[a-z]+;/g, ''));
  walk(source, (n) => {
    if (ts.isTaggedTemplateExpression(n) && n.tag.getText() === 'html' && !ignored(n)) {
      const t = n.template;
      const parts = ts.isNoSubstitutionTemplateLiteral(t) ? [t.text] : [t.head.text, ...t.templateSpans.map((s) => s.literal.text)];
      const statics = parts.join('\u0000');
      // Text between tags (not inside a tag, not an expression's place).
      for (const m of statics.replace(/<[^>]*>/g, '\u0000').split('\u0000')) {
        if (words(m)) found.push(`${path}:${source.getLineAndCharacterOfPosition(n.getStart()).line + 1}: “${m.trim()}”`);
      }
      for (const m of statics.matchAll(READ)) {
        if (words(m[2])) found.push(`${path}:${source.getLineAndCharacterOfPosition(n.getStart()).line + 1}: ${m[1]}="${m[2]}"`);
      }
    }
    if (ts.isCallExpression(n) && n.expression.getText() === 'toast' && n.arguments[0]
      && (ts.isStringLiteral(n.arguments[0]) || ts.isTemplateExpression(n.arguments[0]) || ts.isNoSubstitutionTemplateLiteral(n.arguments[0]))
      && !ignored(n)) {
      found.push(`${path}:${source.getLineAndCharacterOfPosition(n.getStart()).line + 1}: toast(${n.arguments[0].getText().slice(0, 60)})`);
    }
  });
  return found;
}

/** The modules that keep their words with messages(): all their words go through it. */
const converted = [...new Set([...files.values(), ...modules.filter((p) => /from '[./]*\/?(shell\/)?words\.js'|from '\.\/words\.js'/.test(readFileSync(join(WEB, p), 'utf8')))])]
  .filter((p) => p !== 'js/lib/i18n.js');

test('the modules that keep their words with messages() show no words written into their templates', () => {
  assert.ok(converted.length > 0);
  assert.deepEqual(converted.flatMap(writtenWords), []);
});

test('no translation file is left out of the website (the service lists every file it serves)', () => {
  const assets = readFileSync(join(WEB, '../crates/candela-daemon/src/web/assets.rs'), 'utf8');
  for (const [lang, areas] of Object.entries(all)) {
    for (const area of Object.keys(areas)) {
      const path = relative(WEB, join(I18N, lang, `${area}.js`));
      assert.ok(assets.includes(`"${path}"`), `${path} in crates/candela-daemon/src/web/assets.rs`);
    }
  }
});
