// The pages load the first time they open (core.js, registerPage): main.js
// registers each page with the module that sets it, nothing the website loads at
// the start imports a page's module, and every element a page shows is defined by
// a module the start or the page loads (pages import each component from its own
// file, not the whole kit).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const WEB = fileURLToPath(new URL('../', import.meta.url));
const read = (/** @type {string} */ path) => readFileSync(join(WEB, path), 'utf8');

/** The pages main.js registers, as name → module (relative to web/). */
function registered() {
  const main = read('js/main.js');
  return new Map([...main.matchAll(/registerPage\('([\w-]+)', \(\) => import\('\.\/(pages\/[\w-]+\.js)'\)\);/g)]
    .map((m) => [m[1], `js/${m[2]}`]));
}

/** The pages the modules in js/pages/ set (`PAGES.<name> = `, `PAGES['<name>'] = `), as name → module. */
function setByModules() {
  /** @type {Map<string, string>} */
  const out = new Map();
  for (const file of readdirSync(join(WEB, 'js/pages'), { recursive: true, encoding: 'utf8' })) {
    if (!file.endsWith('.js')) continue;
    for (const m of read(`js/pages/${file}`).matchAll(/^PAGES(?:\.([\w]+)|\['([\w-]+)'\]) = /gm)) out.set(m[1] ?? m[2], `js/pages/${file}`);
  }
  return out;
}

/** A module's code without its comments. @param {string} path */
const code = (path) => read(path).replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');

/**
 * The modules a module imports, as paths relative to web/: with `import(…)` too
 * when `dynamic`.
 * @param {string} path @param {boolean} [dynamic]
 */
function imports(path, dynamic = false) {
  const text = code(path);
  const specs = [
    ...[...text.matchAll(/^\s*(?:import|export)\b[^'"`;]*?\bfrom\s*['"]([^'"]+)['"]/gm)].map((m) => m[1]),
    ...[...text.matchAll(/^\s*import\s*['"]([^'"]+)['"]/gm)].map((m) => m[1]),
    ...(dynamic ? [...text.matchAll(/\bimport\(\s*['"]([^'"]+)['"]\s*\)/g)].map((m) => m[1]) : []),
  ];
  return specs.map((s) => (s.startsWith('/') ? s.slice(1) : relative(WEB, join(WEB, dirname(path), s))));
}

/**
 * The modules `from` loads, itself included: what it imports, and what those
 * import, with `import(…)` too when `dynamic`.
 * @param {string} from @param {boolean} [dynamic]
 */
function loads(from, dynamic = false) {
  const seen = new Set([from]);
  const todo = [from];
  while (todo.length) {
    for (const dep of imports(/** @type {string} */ (todo.pop()), dynamic)) {
      assert.ok(existsSync(join(WEB, dep)), `${dep} doesn't exist`);
      if (!seen.has(dep)) { seen.add(dep); todo.push(dep); }
    }
  }
  return seen;
}

test('every page main.js registers is set by the module it loads', () => {
  const pages = registered();
  assert.ok(pages.size >= 13, `main.js registers only ${pages.size} pages`);
  for (const [name, file] of pages) {
    assert.ok(existsSync(join(WEB, file)), `${file} (page ${name}) doesn't exist`);
    // A name with a dash is set as PAGES['gpu-test'].
    assert.match(read(file), new RegExp(`^PAGES(\\.${name}|\\['${name}'\\]) = `, 'm'), `${file} doesn't set PAGES.${name}`);
  }
});

test('every page a module sets is registered, so its address works before it loads', () => {
  const pages = registered();
  assert.deepEqual([...setByModules().keys()].filter((name) => !pages.has(name)), []);
});

test('the start imports no page: they load when they open', () => {
  const start = loads('js/main.js');
  assert.ok(start.has('js/core.js') && start.has('js/shell.js'), 'the walk missed the shell');
  assert.deepEqual([...start].filter((f) => f.startsWith('js/pages/')), []);
});

// A module may also show an element that a module it loads itself with import()
// defines: the shell's Now block fills in once its module has loaded after the
// start (shell/app.js), as an element defined late does.
test('every element a page shows is defined by the start, by a module the page loads, or by one the module showing it loads', () => {
  /** The module that defines each element. @type {Map<string, string>} */
  const definers = new Map();
  for (const file of readdirSync(join(WEB, 'js'), { recursive: true, encoding: 'utf8' })) {
    if (!file.endsWith('.js')) continue;
    for (const m of code(`js/${file}`).matchAll(/customElements\.define\(\s*['"](cd-[\w-]+)['"]/g)) definers.set(m[1], `js/${file}`);
  }
  assert.ok(definers.size > 40, `only ${definers.size} elements found`);
  const start = loads('js/main.js');
  const problems = [];
  for (const [name, file] of registered()) {
    const loaded = new Set([...start, ...loads(file, true)]);
    for (const module of loaded) {
      const own = new Set(imports(module, true));
      for (const m of code(module).matchAll(/['"`<](cd-[a-z][\w-]*)\b/g)) {
        const definer = definers.get(m[1]);
        if (definer && !loaded.has(definer) && !own.has(definer)) problems.push(`${name}: ${module} shows <${m[1]}>, which ${definer} defines`);
      }
    }
  }
  assert.deepEqual([...new Set(problems)], []);
});
