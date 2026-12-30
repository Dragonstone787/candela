// Builds the website into dist/www (or the folder named): node site/build.mjs [folder]
// The program's demo (web/demo) is in it as demo/, and the front page's lights use its effects.
import fs from 'node:fs';
import path from 'node:path';
import { LEGAL, ORIGIN, SITE, REPO, drawings, headings, pages } from './lib.mjs';
import { devices, modulesOf } from './devices.mjs';
import { LANGUAGES, dirOf, problems, scripted, sourceOf, speak, t } from './i18n.mjs';
import { layout, sidebar, titleOf } from './pages/layout.mjs';
import { home } from './pages/home.mjs';
import { feature } from './pages/feature.mjs';
import { FEATURES } from './features.mjs';
import { docsHome } from './pages/docs.mjs';
import { devHome, structure } from './pages/dev.mjs';
import { real } from './pages/article.mjs';
import { build as buildDemo } from '../web/demo/tools/build.js';

const out = path.resolve(process.argv[2] || path.join(REPO, 'dist/www'));
fs.rmSync(out, { recursive: true, force: true }); fs.mkdirSync(out, { recursive: true });
fs.cpSync(path.join(SITE, 'static'), out, { recursive: true });
fs.cpSync(path.join(REPO, 'docs/images'), path.join(out, 'images'), { recursive: true });
// The demo is a copy of the program's website with the libraries, fonts and themes in it, so their notices are here too.
for (const [from, to] of Object.entries(LEGAL)) fs.copyFileSync(path.join(REPO, from), path.join(out, to));

// The demo is built again only when something in web/ is newer than it.
const demo = path.join(REPO, 'dist/demo'), stamp = path.join(demo, 'index.html'), parts = [...fs.readdirSync(path.join(REPO, 'web')).filter((n) => n !== 'node_modules' && n !== 'test').map((n) => path.join(REPO, 'web', n)), path.join(REPO, 'crates/candela-daemon/src/web')];
const files = parts.flatMap((p) => (fs.statSync(p).isDirectory() ? fs.readdirSync(p, { recursive: true }).map((f) => path.join(p, f)) : [p]));
if (!fs.existsSync(stamp) || files.some((f) => fs.statSync(f).mtimeMs > fs.statSync(stamp).mtimeMs)) { const fresh = `${demo}-${process.pid}`; await buildDemo(fresh); fs.rmSync(demo, { recursive: true, force: true }); fs.renameSync(fresh, demo); } // beside it first: the live server may build at the same time
fs.cpSync(demo, path.join(out, 'demo'), { recursive: true });

// The effects of the picker, with the settings the program gives them at first; the gauge runs across the whole desk.
const catalogue = JSON.parse(fs.readFileSync(path.join(REPO, 'web/demo/data/api.json'), 'utf8'))['/api/effects'].is.effects;
const picked = ['rainbow_wave', 'plasma', 'watercolour', 'fire', 'gradient', 'gauge'].map((kind) => catalogue.find((e) => e.kind === kind));
const effects = Object.fromEntries(picked.map((e) => [e.kind, { ...e.example, ...(e.kind === 'gauge' ? { direction: 'left_to_right' } : {}) }]));

const all = pages(); let n = 0;
const js = (name, value) => { fs.mkdirSync(path.dirname(path.join(out, name)), { recursive: true }); fs.writeFileSync(path.join(out, name + '.js'), `window.CANDELA_${path.basename(name).toUpperCase()}=${JSON.stringify(value)};\n`); };
js('drawings', Object.fromEntries(Object.entries(drawings).map(([k, d]) => [k, { size: d.size, leds: d.leds }])));
js('effects', effects);
// What the front page's live parts need: the made-up PC's fans, the overlay as the program has it at first, and the ready-made layouts.
const recorded = (name) => JSON.parse(fs.readFileSync(path.join(REPO, 'web/demo/data', name), 'utf8')), api = recorded('api.json'), osd = api['/api/osd'].is, signals = recorded('signals.json').catalog;
js('tries', { fans: api['/api/fans'].is, osd: { metrics: osd.metrics, signals: signals.filter((x) => osd.settings.layers.some((l) => l.metrics.includes(x.name))), settings: osd.settings }, layouts: recorded('lcd-presets.json').presets.filter((p) => !/picture/.test(p.id)).map(({ id, suits, sizes, layout }) => ({ id, suits, size: sizes[0], layout })) });
const models = devices(modulesOf(path.join(SITE, '../web/demo/data/modules.json')));
// English last: index.js beside the front page is the file that says a build is whole (serve.mjs).
for (const { id } of LANGUAGES.toReversed()) {
  await speak(id); const dir = dirOf(id);
  const put = (p) => { const f = path.join(out, dir, p.url, 'index.html'); fs.mkdirSync(path.dirname(f), { recursive: true }); fs.writeFileSync(f, layout(p)); n++; };
  put({ url: '', title: '', section: 'home', body: home({ effects: picked }), scripts: ['drawings.js', 'effects.js', 'tries.js', 'lights.js', 'live.js'] });
  for (const f of FEATURES) put({ url: f.id + '/', title: t(f.name), section: 'features', body: feature(f) });
  put({ url: 'docs/', title: t('Documentation'), section: 'docs', body: docsHome(), side: sidebar(false, 'docs/') });
  put({ url: 'dev/', title: 'Developer documentation', section: 'dev', english: true, body: devHome(), side: sidebar(true, 'dev/') });
  for (const p of all) {
    if (p.url === 'dev/structure/') { put({ ...p, section: 'dev', cls: 'broad', english: true, body: structure(), side: sidebar(true, p.url), scripts: ['structure.js'] }); continue; }
    const a = real(p);
    put({ ...p, title: titleOf(p), section: p.dev ? 'dev' : 'docs', english: a.english, body: a.body, toc: a.toc, side: sidebar(p.dev, p.url) });
  }
  fs.writeFileSync(path.join(out, dir, '404.html'), layout({ url: '', title: t('Page not found'), section: 'lost', lost: true, body: `<section class="wrap lost"><h1>${t('Page not found')}</h1><p>${t("There's nothing at this address.")}</p><p><a class="btn" href="~/">${t('To the front page')}</a></p></section>` }));
  if (id !== 'en') js(dir + 'words', scripted(path.join(SITE, 'static')));
  js(dir + 'devices', { ...models, kinds: models.kinds.map((x) => t(x) + (id === 'en' ? '' : ' ' + x)), does: models.does.map((x) => t(x)), dark: models.does.indexOf('Not driven'), limits: models.limits.map((x) => t(x)) });
  js(dir + 'index', all.map((p) => [titleOf(p), p.url, p.dev ? 1 : 0, headings(sourceOf(p.src).file).filter(([d]) => d === 2).map(([, h]) => h)]));
}
// For search engines: every page in the languages it is really written in.
const listed = fs.readdirSync(out, { recursive: true }).filter((f) => f.endsWith('index.html') && !f.startsWith('demo')).map((f) => [f, fs.readFileSync(path.join(out, f), 'utf8').match(/<link rel="canonical" href="([^"]+)"/)?.[1]]).filter(([f, u]) => u === `${ORIGIN}/${f.replaceAll(path.sep, '/').replace(/index\.html$/, '')}`).map(([, u]) => u).sort();
fs.writeFileSync(path.join(out, 'sitemap.xml'), `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${listed.map((u) => `<url><loc>${u}</loc></url>`).join('\n')}\n</urlset>\n`);
fs.writeFileSync(path.join(out, 'robots.txt'), `User-agent: *\nAllow: /\nSitemap: ${ORIGIN}/sitemap.xml\n`);
// every link inside the site must lead somewhere
let bad = 0;
for (const f of fs.readdirSync(out, { recursive: true }).filter((f) => f.endsWith('.html'))) {
  for (const [, u] of fs.readFileSync(path.join(out, f), 'utf8').matchAll(/(?:href|src|srcset)="([^"#?]+)(?:[#?][^"]*)?"/g)) {
    if (/^(https?:|data:)/.test(u)) continue;
    const t = path.join(out, u.startsWith('/') ? '' : path.dirname(f), u); if (!fs.existsSync(t) || (fs.statSync(t).isDirectory() && !fs.existsSync(path.join(t, 'index.html')))) { console.error(`${f}: ${u} leads nowhere`); bad++; }
  }
}
// and a link to a place on a page to a place that is there
const page = new Map(), ids = (f) => page.get(f) ?? page.set(f, new Set([...fs.readFileSync(f, 'utf8').matchAll(/ id="([^"]+)"/g)].map((m) => m[1]))).get(f);
for (const f of fs.readdirSync(out, { recursive: true }).filter((f) => f.endsWith('.html') && !f.startsWith('demo'))) {
  for (const [, u, h] of fs.readFileSync(path.join(out, f), 'utf8').matchAll(/href="([^"#?:]*)#([^"/][^"]*)"/g)) {
    const to = path.join(out, path.dirname(f), u, u === '' ? path.basename(f) : 'index.html'); if (!u.includes('demo/') && fs.existsSync(to) && !ids(to).has(decodeURIComponent(h)) && !fs.readFileSync(to, 'utf8').includes(`data-hash="${h}"`)) { console.error(`${f}: ${u}#${h} isn't there`); bad++; }
  }
}
const words = await problems(); for (const w of words.slice(0, 60)) console.error(w); if (words.length > 60) console.error(`and ${words.length - 60} more`);
console.log(`${n} pages in ${path.relative(process.cwd(), out)}, ${bad} dead links`); process.exitCode = bad || words.length ? 1 : 0;
