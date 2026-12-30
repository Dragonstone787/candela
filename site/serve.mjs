// The website while it is being written: node site/serve.mjs [--host 0.0.0.0] [--port 5185]
// Builds again when a file in site/, docs/ or web/ changes and reloads the open pages. A build that fails leaves the last
// good one standing and says on the page what is wrong. Nothing of this is in the built site.
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { SITE, REPO } from './lib.mjs';

const arg = (name, value) => { const i = process.argv.indexOf('--' + name); return i > 0 ? process.argv[i + 1] : value; };
const host = arg('host', '127.0.0.1'), port = +arg('port', 5185);
const TYPES = { html: 'text/html; charset=utf-8', json: 'application/json', css: 'text/css; charset=utf-8', js: 'text/javascript; charset=utf-8', svg: 'image/svg+xml', webp: 'image/webp', png: 'image/png', woff2: 'font/woff2', txt: 'text/plain; charset=utf-8' };
const LIVE = `<script>(() => { let lost = false; const s = new EventSource('/__live'), say = (t) => { let e = document.getElementById('__wrong'); if (!e) { e = document.createElement('pre'); e.id = '__wrong'; e.style.cssText = 'position:fixed;inset:auto 0 0 0;z-index:99;margin:0;padding:16px 20px;max-height:50%;overflow:auto;background:#7a1712;color:#fff;font:14px/1.5 monospace;white-space:pre-wrap'; document.body.append(e); } e.textContent = t; };
s.addEventListener('reload', () => location.reload()); s.addEventListener('wrong', (e) => say(JSON.parse(e.data))); s.onerror = () => { lost = true; }; s.onopen = () => { if (lost) location.reload(); }; })();</script>`;

let turn = 0, dir = null, wrong = '', building = false, again = false; const open = new Set();
const send = (event, data) => { for (const r of open) r.write(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`); };
// Each build goes into the other one of two folders, so a page is never read from a half written one. The demo's page stays as it is: its policy allows no script of ours.
function build(why) {
  if (building) { again = true; return; } building = true; const to = path.join(REPO, 'dist', 'live-' + (turn ^= 1)), t = performance.now(); let text = '';
  fs.rmSync(to, { recursive: true, force: true }); // what an earlier build left there must not pass for this one
  const p = spawn(process.execPath, [path.join(SITE, 'build.mjs'), to], { cwd: REPO }); p.stdout.on('data', (d) => { text += d; }); p.stderr.on('data', (d) => { text += d; });
  p.on('close', (code) => {
    building = false; const whole = fs.existsSync(path.join(to, 'index.js')); // the last file written: dead links alone still give a site
    if (whole) dir = to; else turn ^= 1; wrong = code ? text.trim() : '';
    console.log(`${why}: ${code ? 'something is wrong\n' + wrong : `built in ${Math.round(performance.now() - t)} ms`}`);
    if (whole) send('reload', ''); if (code) setTimeout(() => send('wrong', wrong), whole ? 800 : 0);
    if (again) { again = false; build('changed meanwhile'); }
  });
}
// Folders are watched, not files: a file that is saved by putting a new one in its place is noticed too.
let timer; const watched = new Set();
function watch(d) {
  if (watched.has(d)) return; watched.add(d);
  const w = fs.watch(d, (_, f) => {
    if (!f || /^[.#]|~$|\.sw.$|^node_modules$/.test(f)) return; const at = path.join(d, f);
    if (fs.statSync(at, { throwIfNoEntry: false })?.isDirectory()) watch(at);
    clearTimeout(timer); timer = setTimeout(() => build(path.relative(REPO, at)), 120);
  });
  const end = () => { w.close(); watched.delete(d); }; w.on('error', end);
  for (const e of fs.readdirSync(d, { withFileTypes: true })) if (e.isDirectory() && e.name !== 'node_modules') watch(path.join(d, e.name));
}
for (const d of ['site', 'docs', 'web']) watch(path.join(REPO, d));

http.createServer((q, r) => {
  const end = (code, type, body) => { r.writeHead(code, { 'content-type': type, 'cache-control': type === TYPES.woff2 ? 'max-age=86400' : 'no-store', 'x-content-type-options': 'nosniff' }); r.end(q.method === 'HEAD' ? undefined : body); };
  if (q.method !== 'GET' && q.method !== 'HEAD') return end(405, TYPES.txt, 'Only reading here.');
  if (/\/\/|%2f|%5c|\\/i.test(q.url.split('?')[0])) return end(404, TYPES.txt, 'Not here.'); // a page has one address: its links would lead elsewhere from another
  let url; try { url = decodeURIComponent(q.url.split('?')[0]); } catch { return end(400, TYPES.txt, 'Not an address.'); }
  if (url === '/__live') { r.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-store' }); r.write('retry: 1000\n\n'); open.add(r); r.on('close', () => open.delete(r)); if (wrong) r.write(`event: wrong\ndata: ${JSON.stringify(wrong)}\n\n`); return; }
  if (!dir) return end(503, TYPES.html, `<!doctype html><title>Candela</title><body>${wrong ? '' : 'Building.'}${LIVE}`);
  let f = path.join(dir, path.normalize('/' + url)); if (f !== dir && !f.startsWith(dir + path.sep)) return end(404, TYPES.txt, 'Not here.');
  try { if (fs.statSync(f).isDirectory()) { if (!url.endsWith('/')) { r.writeHead(302, { location: encodeURI(url.replace(/^\/+/, '/')) + '/' }); return r.end(); } f = path.join(f, 'index.html'); }
    const body = fs.readFileSync(f), type = TYPES[path.extname(f).slice(1)] || 'application/octet-stream'; end(200, type, type === TYPES.html && !url.startsWith('/demo/') ? body.toString().replace('</body>', () => LIVE + '\n</body>') : body);
  } catch { end(404, TYPES.html, `<!doctype html><title>Not here</title><body><p>There is no page at this address. <a href="/">To the front page</a></p>${LIVE}`); }
}).listen(port, host, () => { console.log(`http://${host}:${port}`); build('start'); });
