// The service's Rust sources for the tests, cut into tokens: the texts, and the code
// between them. Comments and the tests' own code are left out.
import { existsSync, readFileSync, readdirSync } from 'node:fs';

/** A text of the code (`str`), or a piece of code (`t`). @typedef {{ t?: string, str?: string, line: number }} Token */

const PIECES = /\/\/[^\n]*|\/\*[\s\S]*?\*\/|b?r(#*)"([\s\S]*?)"\1|b?"((?:[^"\\]|\\[\s\S])*)"|'(?:[^'\\\n]|\\[^\n]{1,8}?)'|\s+|[A-Za-z_]\w*!?|\d[\w.]*|::|=>|[\s\S]/g;

/** @param {string} text  As it stands between its quotes. */
const plain = (text) => text
  .replace(/\\\n\s*/g, '')
  .replace(/\\u\{([0-9a-fA-F]+)\}/g, (_, hex) => String.fromCodePoint(parseInt(hex, 16)))
  .replace(/\\n/g, '\n')
  .replace(/\\(["'\\])/g, '$1');

/** @param {string} source @returns {Token[]} */
export function tokens(source) {
  const out = /** @type {Token[]} */ ([]);
  let line = 1;
  for (const m of source.matchAll(PIECES)) {
    if (m[2] !== undefined || m[3] !== undefined) out.push({ str: m[2] ?? plain(m[3]), line });
    else if (!/^(\s|\/\/|\/\*)/.test(m[0])) out.push({ t: m[0], line });
    line += m[0].split('\n').length - 1;
  }
  return out;
}

/** Without the items under `#[cfg(test)]` and `#[test]`. @param {Token[]} all */
export function shipped(all) {
  const out = /** @type {Token[]} */ ([]);
  for (let i = 0; i < all.length; i++) {
    const head = all.slice(i, i + 7).map((x) => x.t ?? '""').join('');
    if (!head.startsWith('#[cfg(test)]') && !head.startsWith('#[test]')) { out.push(all[i]); continue; }
    // To the end of the item: its closing brace, or a semicolon outside any bracket.
    let depth = 0;
    for (i += head.startsWith('#[test]') ? 4 : 7; i < all.length; i++) {
      const t = all[i].t ?? '';
      if (/^[([{]$/.test(t)) depth++;
      else if (/^[)\]}]$/.test(t)) { if (--depth === 0 && t === '}') break; }
      else if (t === ';' && depth === 0) break;
    }
  }
  return out;
}

/**
 * The tokens by the item they stand in: the innermost `fn`, else the `const` or
 * `static`, else what is left of the file.
 * @param {Token[]} all @returns {Token[][]}
 */
export function items(all) {
  const rest = /** @type {Token[]} */ ([]);
  const out = [rest];
  const open = [{ list: rest, depth: -1, ends: '' }];
  let depth = 0;
  for (const [i, x] of all.entries()) {
    // (`fn(…)` is a type, `const fn` a function, and `'static` a lifetime.)
    const table = open.length === 1 && (x.t === 'const' || x.t === 'static') && all[i + 1]?.t !== 'fn' && all[i - 1]?.t !== "'";
    const starts = x.t === 'fn' && all[i + 1]?.t !== '(' ? '}' : table ? ';' : '';
    if (starts) {
      const list = /** @type {Token[]} */ ([]);
      out.push(list);
      open.push({ list, depth, ends: starts });
    }
    const top = open[open.length - 1];
    top.list.push(x);
    if (/^[([{]$/.test(x.t ?? '')) depth++;
    else if (/^[)\]}]$/.test(x.t ?? '')) depth--;
    // (A `fn` of a trait has no body.)
    if (open.length > 1 && depth <= top.depth && (x.t === top.ends || (top.ends === '}' && x.t === ';'))) open.pop();
  }
  return out;
}

const CRATES = new URL('../../crates/', import.meta.url);

/** Every source of the service but its tests, as `candela-core/src/sensor.rs`. */
export function sources() {
  const all = readdirSync(CRATES).flatMap((crate) => {
    const src = new URL(`${crate}/src/`, CRATES);
    if (!existsSync(src)) return [];
    return readdirSync(src, { recursive: true, encoding: 'utf8' }).map((f) => `${crate}/src/${f.replaceAll('\\', '/')}`).filter((f) => f.endsWith('.rs'));
  });
  // The files of a `#[cfg(test)] mod name;`, and what is below them.
  const tests = all.flatMap((file) => {
    const own = file.replace(/(\/)(?:mod|lib|main)\.rs$|\.rs$/, '$1');
    const below = own.endsWith('/') ? own : `${own}/`;
    return [...read(file).matchAll(/#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))? )?mod (\w+);/g)].map((m) => below + m[1]);
  });
  return all.filter((file) => !tests.some((t) => file === `${t}.rs` || file.startsWith(`${t}/`)));
}

/** @param {string} file  As {@link sources} names it. */
export const read = (file) => readFileSync(new URL(file, CRATES), 'utf8');
