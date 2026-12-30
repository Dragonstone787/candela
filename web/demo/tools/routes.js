// @ts-check
// The service's routes, read from its source: every `.route("…", …)` under
// crates/candela-daemon/src, so a new one can't be missed.

import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const SOURCE = fileURLToPath(new URL('../../../crates/candela-daemon/src/', import.meta.url));

/** The Rust files under `dir`, without the tests. @param {string} dir @returns {string[]} */
const files = (dir) => readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
  // Tests, and the website's own files (assets.rs), which the demo has as files.
  if (/^(tests|assets)(\.rs)?$/.test(e.name)) return [];
  const path = join(dir, e.name);
  if (e.isDirectory()) return files(path);
  return e.name.endsWith('.rs') ? [path] : [];
});

/**
 * The routes in a Rust source, each with its methods. A test module at the end of
 * the file (`#[cfg(test)] mod … {`) doesn't count.
 * @param {string} text
 * @returns {{ path: string, methods: string[] }[]}
 */
export function routesIn(text) {
  const code = text.split(/^#\[cfg\(test\)\]\s*\n(?:pub(?:\([^)]*\))? )?mod \w+ \{/m)[0];
  const out = [];
  const start = /\.route\(\s*"([^"]+)"\s*,/g;
  for (let m; (m = start.exec(code));) {
    // The handler, up to the parenthesis that closes `.route(`.
    let depth = 1, i = start.lastIndex;
    while (depth > 0 && i < code.length) {
      if (code[i] === '(') depth++;
      else if (code[i] === ')') depth--;
      i++;
    }
    const handler = code.slice(start.lastIndex, i - 1);
    const methods = [...handler.matchAll(/(?:^|[.:\s])(get|post|put|patch|delete)\(/g)].map((x) => x[1].toUpperCase());
    out.push({ path: m[1], methods });
  }
  // One written another way (a constant for its path) would be missed silently.
  const all = (code.match(/\.route\(/g) || []).length;
  if (all !== out.length) throw new Error(`${all - out.length} .route( without its path written out`);
  return out;
}

/** The API's GET routes, sorted. @param {string} [source] */
export function getRoutes(source = SOURCE) {
  const found = new Set();
  for (const file of files(source)) {
    try {
      for (const r of routesIn(readFileSync(file, 'utf8'))) if (r.path.startsWith('/api/') && r.methods.includes('GET')) found.add(r.path);
    } catch (e) {
      throw new Error(`${file}: ${/** @type {Error} */ (e).message}`, { cause: e });
    }
  }
  return [...found].sort();
}
