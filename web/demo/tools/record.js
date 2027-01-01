// @ts-check
// Records the answers of the real demo service (`candela --demo`) for the test
// version of the website (../service.js answers from them). Run through
// scripts/record-demo.sh, again whenever the API's answers change:
//
//   scripts/record-demo.sh [path to the candela program] [folder to write to]
//
// - The service runs alone: an empty environment with folders of its own, no USB
//   devices, no graphics driver, none of this PC's sensors; its processor, drives and
//   so on are the made-up PC's (lhm.js).
// - It is set up as somebody's would be (setup.js), then every GET route of the API
//   that plan.js lists is asked. A route the plan doesn't know, or one it knows and
//   the service no longer has, stops the recording.
// - clean.js puts invented values where something of this PC or of the moment is left,
//   and privacy.js looks through everything before a file is written.
//
// The files (../data/) come out the same when nothing changed.

import { spawn } from 'node:child_process';
import { createServer } from 'node:net';
import { mkdirSync, mkdtempSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { stripVTControlCharacters } from 'node:util';
import { serveLhm } from './lhm.js';
import { getRoutes } from './routes.js';
import { OWN_FILES, PLAN } from './plan.js';
import { EXPECTED, setUp } from './setup.js';
import { clean } from './clean.js';
import { privateIn, thisMachine } from './privacy.js';
import { stable } from './stable.js';

const DATA = process.argv[3] ? resolve(process.argv[3]) : fileURLToPath(new URL('../data/', import.meta.url));
/** An answer longer than this gets a file of its own, loaded when a page asks for it. */
const OWN_FILE = 24_000;

/** What the service says when it finds another one running, and what to do about it. */
const LOCKED = /already drives this computer|Another Candela/;
const ONE_ONLY = `Another Candela runs on this computer, and only one can: each takes the lock /tmp/candela-hardware.lock, also with --demo.
Nothing was recorded. Quit the other one (its tray icon, or the service), then record again.`;

const fail = (/** @type {string} */ why) => { throw new Error(why); };
const sleep = (/** @type {number} */ ms) => new Promise((ok) => setTimeout(ok, ms));

/** A port nobody listens on. @returns {Promise<number>} */
const freePort = () => new Promise((ok, no) => {
  const s = createServer().once('error', no).listen(0, '127.0.0.1', () => {
    const { port } = /** @type {import('node:net').AddressInfo} */ (s.address());
    s.close(() => ok(port));
  });
});

/** Starts the service in a folder of its own. @param {string} program @param {string} dir @param {string} lhm  the pretend sensors' address */
async function start(program, dir, lhm) {
  for (const d of ['home', 'config', 'data', 'cache', 'state', 'run', 'lib']) mkdirSync(join(dir, d));
  // An NVIDIA driver on this PC is found under this name: the folder comes first,
  // and an empty file can't be loaded, so there is none.
  for (const lib of ['libnvidia-ml.so.1', 'libnvidia-ml.so', 'libnvidia-api.so.1']) writeFileSync(join(dir, 'lib', lib), '');
  const off = Object.fromEntries(['asus_power', 'gpu_counters', 'hwinfo', 'hwmon', 'nvml', 'pawnio_cpu', 'superio', 'system', 'wireview'].map((k) => [k, false]));
  writeFileSync(join(dir, 'config.json'), JSON.stringify({ updates: { check: false, auto_install: false }, hid: false, sensors: { ...off, lhm_url: lhm } }));
  const port = await freePort();
  const child = spawn(program, ['--demo', '--no-hid', '--no-gpu-apply', '--open-local-api', '--config', join(dir, 'config.json'), '--bind', `127.0.0.1:${port}`], {
    cwd: dir,
    env: {
      HOME: join(dir, 'home'), PATH: '/usr/bin:/bin', LD_LIBRARY_PATH: join(dir, 'lib'), TMPDIR: join(dir, 'run'),
      XDG_CONFIG_HOME: join(dir, 'config'), XDG_DATA_HOME: join(dir, 'data'), XDG_CACHE_HOME: join(dir, 'cache'),
      XDG_STATE_HOME: join(dir, 'state'), XDG_RUNTIME_DIR: join(dir, 'run'),
      // The service's own demo cards are enough; not one simulated card of every model too.
      CANDELA_DEMO_GPUS: 'none',
    },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  let log = '';
  for (const s of [child.stdout, child.stderr]) s.on('data', (d) => { log = (log + d).slice(-8000); });
  let ended = false;
  const gone = new Promise((ok) => child.once('exit', ok)).then(() => { ended = true; });
  return { url: `http://127.0.0.1:${port}`, ended: () => ended, log: () => stripVTControlCharacters(log), stop: async () => { child.kill('SIGTERM'); await Promise.race([gone, sleep(8000)]); child.kill('SIGKILL'); } };
}

/** @param {string} program */
async function record(program) {
  const routes = getRoutes();
  const unknown = routes.filter((r) => !Object.hasOwn(PLAN, r));
  const gone = Object.keys(PLAN).filter((r) => !routes.includes(r));
  if (unknown.length) fail(`GET routes the demo doesn't know: ${unknown.join(', ')}. Say in web/demo/tools/plan.js what it makes of them.`);
  if (gone.length) fail(`routes in web/demo/tools/plan.js that the service doesn't have: ${gone.join(', ')}`);

  const dir = mkdtempSync(join(tmpdir(), 'candela-record-'));
  const lhm = await serveLhm();
  const service = await start(program, dir, lhm.url);
  try {
    /** @param {string} method @param {string} path @param {unknown} [body] */
    const ask = (method, path, body) => fetch(service.url + path, {
      method, headers: body === undefined ? { Origin: service.url } : { Origin: service.url, 'Content-Type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body),
    });
    /** @param {string} method @param {string} path @param {unknown} [body] */
    const call = async (method, path, body) => {
      const r = await ask(method, path, body);
      const text = await r.text();
      if (!r.ok) fail(`${method} ${path}: ${r.status} ${text.slice(0, 400)}`);
      return text ? JSON.parse(text) : null;
    };
    for (let i = 0; ; i++) {
      const ready = await call('GET', '/api/sensors').then((d) => EXPECTED.every((id) => d.readings.some((/** @type {any} */ r) => r.id === id)), () => false);
      if (ready) break;
      if (service.ended()) fail(`${LOCKED.test(service.log()) ? ONE_ONLY : 'the service stopped by itself.'} Its last words:\n${service.log()}`);
      if (i > 60) fail(`the service didn't start, or doesn't read the made-up PC. Its last words:\n${service.log()}`);
      await sleep(500);
    }
    await setUp(call);
    // Fan speeds settle, the screens draw and every reading has been read again.
    await sleep(6000);

    /** What is kept: by path, an answer with its status when it isn't 200. @type {Record<string, any>} */
    const kept = {};
    const take = async (/** @type {string} */ path) => {
      const r = await ask('GET', path);
      const text = await r.text();
      if (r.status >= 500) fail(`GET ${path}: ${r.status} ${text.slice(0, 400)}`);
      const value = text === '' ? null : JSON.parse(text);
      kept[path] = r.status === 200 ? { is: value } : { status: r.status, is: value };
    };
    const got = (/** @type {string} */ path) => kept[path]?.is ?? fail(`${path} is needed before it was asked`);
    const plain = routes.filter((r) => 'keep' in PLAN[r] || 'query' in PLAN[r]);
    await Promise.all(plain.map((r) => take('query' in PLAN[r] ? `${r}?${PLAN[r].query}` : r)));
    await Promise.all(routes.flatMap((r) => {
      const how = PLAN[r];
      return 'each' in how ? how.each(got).map((/** @type {string} */ id) => take(r.replace(/\{\w+\}/, encodeURIComponent(id)))) : [];
    }));
    for (const r of routes) { const how = PLAN[r]; if ('made' in how) kept[r] = { is: how.made(got) }; }

    const found = [];
    const machine = thisMachine();
    for (const [path, k] of Object.entries(kept)) {
      if ('is' in k) k.is = clean(path, k.is, k.status ?? 200);
      found.push(...privateIn(k, machine, path));
    }
    if (found.length) fail(`${found.length} things of this PC or of this moment are left in the answers; web/demo/tools/clean.js should replace them:\n  ${found.slice(0, 60).join('\n  ')}`);
    write(kept);
  } finally {
    await service.stop();
    lhm.close();
    rmSync(dir, { recursive: true, force: true });
  }
}

/** Writes the files: api.json with the short answers, and one file for each long one. @param {Record<string, any>} kept */
function write(kept) {
  /** @type {Record<string, any>} */
  const api = {};
  /** @type {Record<string, string>} */
  const files = {};
  for (const path of Object.keys(kept).sort()) {
    const k = kept[path];
    const text = 'is' in k && !k.status ? stable(k.is) : '';
    if (text.length > OWN_FILE) {
      const file = `${path.replace(/^\/api\//, '').replace(/[^a-z0-9]+/gi, '-')}.json`;
      files[file] = text;
      api[path] = { file };
    } else api[path] = k;
  }
  files['api.json'] = stable(api);
  mkdirSync(DATA, { recursive: true });
  for (const f of readdirSync(DATA)) if (!Object.hasOwn(files, f) && !OWN_FILES.includes(f)) rmSync(join(DATA, f));
  for (const [f, body] of Object.entries(files)) writeFileSync(join(DATA, f), body);
  const size = Object.keys(files).reduce((n, f) => n + statSync(join(DATA, f)).size, 0);
  console.log(`${Object.keys(kept).length} answers in ${Object.keys(files).length} files, ${Math.round(size / 1000)} kB, in ${DATA}`);
}

const program = process.argv[2];
if (!program) fail('which candela program? (scripts/record-demo.sh finds it)');
await record(resolve(program));
