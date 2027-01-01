// @ts-check
// Builds the demo's folder: `node web/demo/tools/build.js <folder>` (site/build.mjs
// runs it). The files are those Candela serves (the list in assets.rs), as they are; next
// to them, in demo/, the demo's modules and what was recorded. Only index.html differs:
// addresses without the leading `/`, so the folder works under any address, the content
// security policy as a meta tag, the sheets joined, and the demo's entry before main.js.

import { cp, mkdir, readFile, readdir, stat, writeFile } from 'node:fs/promises';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';
import { joinSheets, scriptHashes, startModules } from '../../test/browser/harness.js';

const WEB = fileURLToPath(new URL('../../', import.meta.url));
const ASSETS_RS = join(WEB, '../crates/candela-daemon/src/web/assets.rs');
/** What the demo asks for before the website shows anything. */
const FIRST = ['api.json', 'layout.json', 'themes.json'];

/** The website's files, as Candela serves them. */
export async function assets() {
  const list = /ASSETS: &\[Asset\] = assets!\[([^\]]*)\]/.exec(await readFile(ASSETS_RS, 'utf8'));
  const paths = [...(list?.[1] ?? '').matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  if (!paths.includes('js/main.js')) throw new Error('assets.rs: the list of the website’s files isn’t where it was');
  return paths;
}

/** The version in the workspace's Cargo.toml, which Candela is built as. */
export async function cargoVersion() {
  const toml = await readFile(join(WEB, '../Cargo.toml'), 'utf8');
  const v = /\[workspace\.package\][^[]*?\nversion = "([^"]+)"/.exec(toml)?.[1];
  if (!v) throw new Error('Cargo.toml: no version under [workspace.package]');
  return v;
}

/**
 * The recorded answers (api.json, as text) with the version they were recorded with,
 * the status's, replaced everywhere by `version`.
 * @param {string} text @param {string} version
 */
export function asVersion(text, version) {
  const was = JSON.parse(text)['/api/status']?.is?.version;
  if (typeof was !== 'string' || !was) throw new Error('api.json: the status has no version');
  return text.replaceAll(JSON.stringify(was), JSON.stringify(version));
}

/** index.html for the demo. @param {string} page @param {string[]} modules  What js/main.js and the demo's entry import as they start. */
export function demoPage(page, modules) {
  /** @param {string} from @param {string} to */
  const swap = (from, to) => {
    if (page.split(from).length !== 2) throw new Error(`index.html: "${from}" isn't there once`);
    page = page.replace(from, () => to);
  };
  const policy = `default-src 'self'; script-src 'self' ${scriptHashes(page).join(' ')}; style-src 'self'; img-src 'self' data: blob:; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'`;
  swap('<meta charset="utf-8">', `<meta charset="utf-8">\n  <meta http-equiv="Content-Security-Policy" content="${policy}">\n  <meta name="referrer" content="no-referrer">`);
  swap('<title>Candela</title>', '<title>Candela demo</title>');
  swap('href="/icon.svg"', 'href="icon.svg"');
  // The demo isn't something for a home screen.
  swap('  <link rel="apple-touch-icon" href="/icons/apple-touch-icon.png">\n  <link rel="manifest" href="/manifest.webmanifest">\n', '');
  swap('href="/app.css">', 'href="app.css">\n  <link rel="stylesheet" href="demo/demo.css">');
  swap('<script type="module" src="/js/main.js"></script>', [
    ...FIRST.map((f) => `<link rel="preload" as="fetch" crossorigin href="demo/data/${f}">`),
    ...modules.map((m) => `<link rel="modulepreload" href="${m}">`),
    '<script type="module" src="demo/demo.js"></script>',
    '<script type="module" src="js/main.js"></script>',
  ].join('\n  '));
  const absolute = page.match(/\b(?:href|src)="\/[^"]*"/);
  if (absolute) throw new Error(`index.html still has ${absolute[0]}`);
  return page;
}

/** @param {string} out */
export async function build(out) {
  // Its sheets are joined into app.css.
  const paths = (await assets()).filter((p) => p === 'app.css' || !p.endsWith('.css'));
  for (const dir of new Set(paths.map((p) => dirname(p)))) await mkdir(join(out, dir), { recursive: true });
  await Promise.all(paths.map((p) => cp(join(WEB, p), join(out, p))));
  await cp(join(WEB, 'demo'), join(out, 'demo'), { recursive: true, filter: (from) => !relative(join(WEB, 'demo'), from).startsWith('tools') });
  // The screens' font, which the screen designer draws with: the service has it from the screens' own code.
  await cp(join(WEB, '../crates/candela-lcd/assets/Barlow-SemiBold.ttf'), join(out, 'fonts/barlow-semibold.ttf'));
  // The recorded data lies in lines in the repository, for its diffs. The demo calls itself the version being built,
  // not the one it was recorded with.
  const data = join(out, 'demo/data'), version = await cargoVersion();
  for (const f of await readdir(data)) {
    const text = JSON.stringify(JSON.parse(await readFile(join(data, f), 'utf8')));
    await writeFile(join(data, f), f === 'api.json' ? asVersion(text, version) : text);
  }
  const demo = (await startModules(WEB, '/demo/demo.js')).map((m) => m.slice(1)), main = (await startModules(WEB, '/js/main.js')).map((m) => m.slice(1));
  const first = [...new Set([...demo, ...main])];
  await writeFile(join(out, 'app.css'), await joinSheets(await readFile(join(WEB, 'app.css'), 'utf8'), (p) => readFile(join(WEB, p), 'utf8')));
  await writeFile(join(out, 'index.html'), demoPage(await readFile(join(WEB, 'index.html'), 'utf8'), first));
  return first;
}

/** Every file of a folder with its size, as it is and as gzip sends it. @param {string} dir */
export async function sizes(dir) {
  const files = (await readdir(dir, { recursive: true, withFileTypes: true })).filter((f) => f.isFile()).map((f) => join(f.parentPath, f.name));
  return Promise.all(files.map(async (f) => ({ path: relative(dir, f), size: (await stat(f)).size, sent: gzipSync(await readFile(f)).length })));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const out = process.argv[2];
  if (!out) throw new Error('Name the folder to build into.');
  const first = await build(out), all = await sizes(out);
  const kb = (/** @type {number} */ n) => `${Math.round(n / 1000)} kB`, sum = (/** @type {typeof all} */ l, /** @type {'size' | 'sent'} */ k) => kb(l.reduce((n, f) => n + f[k], 0));
  const start = all.filter((f) => ['index.html', 'app.css', 'icon.svg', 'demo/demo.css', ...FIRST.map((x) => `demo/data/${x}`), ...first].includes(f.path));
  console.log(`${out}: ${all.length} files, ${sum(all, 'size')}, ${sum(all, 'sent')} as sent (gzip). To start, before the page's own modules: ${start.length} files, ${sum(start, 'sent')}.`);
}
