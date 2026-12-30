// Measures what the service costs while it runs: each thread's CPU time and
// wake-ups, memory and allocations, in demo mode, in a few situations. Linux only
// (it reads /proc). docs/research/service-performance.md has the results and how
// to read them.
//
//   npm run bench:service -- <candela> [<candela> …] [--runs=N] [--seconds=N]
//                            [--only=idle,moving,…] [--allocs] [--port=N] [--json=<file>]
//
// Several programs (say, a build of main and one of this tree) take turns, so a
// machine that is busy with something else is as busy for each. Build them with
// `cargo build --release -p candela-daemon` and copy the first one away.
//
// - CPU: /proc/<pid>/task/<tid>/schedstat (nanoseconds on a processor), as
//   milliseconds per second: 10 is 1 % of one core.
// - wake-ups: the threads' voluntary context switches (each is a wait that
//   ended), per second. Involuntary ones, which other programs cause, are apart.
// - memory, at the end, from smaps_rollup: PSS, and of it the service's own data
//   ("Anonymous"); the rest is mostly the program file, which the system can drop.
// - `--allocs`: allocations per second and thread, with scripts/alloc-count.c
//   loaded into the service. It changes the CPU time, so that run is its own.
//
// One Candela runs per computer (hardware_claim.rs), so a run waits while another
// one, such as a demo started elsewhere, holds that claim. One service goes through
// all situations, which takes about a minute.
//
// Every service gets its own folders and settings, `--no-hid` (it never opens a
// device of this machine), no update checks and no hwmon sensors: reading some
// hwmon chips makes the kernel talk to a USB device. The pages are the real
// website in a headless Chromium, whose own work isn't counted.

import { execFileSync, spawn } from 'node:child_process';
import { createSocket } from 'node:dgram';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { findChromium, findPlaywright, missing } from './harness.js';

const args = process.argv.slice(2);
const opt = (/** @type {string} */ name) => args.find((a) => a.startsWith(`--${name}=`))?.slice(name.length + 3);
const programs = args.filter((a) => !a.startsWith('--')).map((p) => resolve(process.env.INIT_CWD ?? '.', p));
const RUNS = Number(opt('runs') ?? 3);
const SECONDS = Number(opt('seconds') ?? 6);
const PORT = Number(opt('port') ?? 7860);
const ALLOCS = args.includes('--allocs');
/** How long a service runs before it is measured (start-up work is over then), and each situation before it is. */
const START_S = Number(opt('start') ?? 8);
const SETTLE_S = Number(opt('settle') ?? 3);
const REPO = join(dirname(fileURLToPath(import.meta.url)), '..', '..', '..');

if (!programs.length || process.platform !== 'linux') {
  console.log('usage (Linux): npm run bench:service -- <candela> [<candela> …] [--runs=N] [--seconds=N] [--only=…] [--allocs] [--json=<file>]');
  process.exit(1);
}

const solid = { layers: [{ name: 'Base', effect: { type: 'solid', color: '#ff8800' } }], reactions: [], devices: {} };
const wave = { layers: [{ name: 'Base', effect: { type: 'rainbow_wave', speed: 0.15 } }], reactions: [], devices: {} };
/** Nothing moves but a value that follows a sensor. */
const bound = {
  layers: [{ name: 'Load', effect: { type: 'gauge', value: { signal: 'cpu.load', input: [0, 100], output: [0, 1] } } }],
  reactions: [],
  devices: {},
};

/**
 * @typedef {{ key: string, name: string, scene: unknown, page?: string, lights?: number }} Situation
 * `page`: the website open there; `lights`: pretended network lights beside the demo's devices.
 */
/** @type {Situation[]} */
const SITUATIONS = [
  { key: 'idle', name: 'still scene, no page', scene: solid },
  { key: 'bound', name: 'still scene on a sensor, no page', scene: bound },
  { key: 'moving', name: 'moving scene, no page', scene: wave },
  { key: 'home', name: 'still scene, Home open', scene: solid, page: '#/home' },
  { key: 'home-moving', name: 'moving scene, Home open', scene: wave, page: '#/home' },
  { key: 'sensors', name: 'still scene, Sensors open', scene: solid, page: '#/sensors' },
  { key: 'sensors-moving', name: 'moving scene, Sensors open', scene: wave, page: '#/sensors' },
  { key: 'many', name: 'moving scene, 20 devices, no page', scene: wave, lights: 10 },
].filter((s) => !opt('only') || opt('only')?.split(',').includes(s.key));

const sleep = (/** @type {number} */ ms) => new Promise((ok) => setTimeout(ok, ms));

/** Pretended WLED lights: their JSON API on ports of 127.0.0.1, and a socket that takes the colours. */
async function wledLights(/** @type {number} */ count) {
  const sink = createSocket('udp4');
  await new Promise((ok, no) => { sink.once('error', no); sink.bind(4048, '127.0.0.1', () => ok(undefined)); });
  const servers = [];
  const lights = [];
  for (let i = 0; i < count; i++) {
    const mac = `0242ac1100${(16 + i).toString(16)}`;
    const info = JSON.stringify({ ver: '0.15.0', leds: { count: 60, rgbw: false }, name: `Light ${i + 1}`, live: false, brand: 'WLED', product: 'FOSS', mac });
    const server = createServer((_, res) => { res.writeHead(200, { 'Content-Type': 'application/json' }); res.end(info); });
    await new Promise((ok) => server.listen(0, '127.0.0.1', () => ok(undefined)));
    const { port } = /** @type {import('node:net').AddressInfo} */ (server.address());
    servers.push(server);
    lights.push({ id: `wled:${mac}`, kind: 'wled', host: '127.0.0.1', port, name: `Light ${i + 1}`, layout: { leds: 60 } });
  }
  return { lights, close: () => { sink.close(); servers.forEach((s) => s.close()); } };
}

/** @typedef {{ name: string, cpu: number, waits: number, forced: number }} Thread */

/** The threads of `pid` now, by id. @returns {Map<string, Thread>} */
function threads(/** @type {number} */ pid) {
  const out = new Map();
  for (const tid of readdirSync(`/proc/${pid}/task`)) {
    try {
      const dir = `/proc/${pid}/task/${tid}`;
      const status = readFileSync(`${dir}/status`, 'utf8');
      const field = (/** @type {string} */ name) => Number(new RegExp(`^${name}:\\s+(\\d+)`, 'm').exec(status)?.[1] ?? 0);
      out.set(tid, {
        name: readFileSync(`${dir}/comm`, 'utf8').trim(),
        cpu: Number(readFileSync(`${dir}/schedstat`, 'utf8').split(' ')[0]) / 1e6,
        waits: field('voluntary_ctxt_switches'),
        forced: field('nonvoluntary_ctxt_switches'),
      });
    } catch { /* it ended meanwhile */ }
  }
  return out;
}

/** Allocations by thread id, from the file scripts/alloc-count.c keeps. */
function allocations(/** @type {string} */ file) {
  /** @type {Map<string, { count: number, bytes: number }>} */
  const out = new Map();
  if (!ALLOCS) return out;
  const b = readFileSync(file);
  for (let at = 0; at + 32 <= b.length; at += 32) {
    const tid = b.readBigUInt64LE(at);
    if (!tid) break;
    out.set(String(tid), { count: Number(b.readBigUInt64LE(at + 8)), bytes: Number(b.readBigUInt64LE(at + 16)) });
  }
  return out;
}

const chromium = SITUATIONS.some((s) => s.page) ? await (async () => {
  const why = await missing();
  if (why) throw new Error(`the situations with a page need a browser: ${why}`);
  return (await findPlaywright())?.chromium.launch({ executablePath: findChromium() ?? undefined, args: ['--disable-gpu'] });
})() : null;

let shim = '';
if (ALLOCS) {
  shim = join(mkdtempSync(join(tmpdir(), 'candela-alloc-')), 'alloc-count.so');
  execFileSync('cc', ['-O2', '-shared', '-fPIC', '-o', shim, join(REPO, 'scripts', 'alloc-count.c')]);
}

/** The first port from `from` on that nobody listens on. @param {number} from @returns {Promise<number>} */
const freePort = (from) => new Promise((ok) => {
  const probe = createServer().once('error', () => ok(freePort(from + 1)));
  probe.listen(from, '127.0.0.1', () => probe.close(() => ok(from)));
});

/** Where a Candela holds the claim on the computer's hardware (hardware_claim.rs). */
const CLAIM = '/tmp/candela-hardware.lock';
/** How long a run waits for its turn. */
const TURN_MS = 60 * 60 * 1000;

/** Whether a Candela runs on this computer now: its claim, as the kernel lists it. */
function claimed() {
  if (!existsSync(CLAIM)) return false;
  const inode = statSync(CLAIM).ino;
  return readFileSync('/proc/locks', 'utf8').split('\n').some((l) => l.includes(' FLOCK ') && l.includes(`:${inode} `));
}

/** Starts `program` once no other Candela runs. @param {() => import('node:child_process').ChildProcess} start @param {string} base */
async function started(start, base) {
  const from = performance.now();
  for (let told = false; performance.now() - from < TURN_MS; await sleep(250)) {
    if (claimed()) {
      if (!told) console.error('(waiting: another Candela runs on this computer)');
      told = true;
      continue;
    }
    const service = start();
    const at = performance.now();
    // It ends by itself, with exit code 0, when another one was faster.
    while (service.exitCode === null && performance.now() - at < 30000) {
      if (await fetch(`${base}/api/status`).then((r) => r.ok, () => false)) return { service, ms: performance.now() - at };
      await sleep(20);
    }
    if (service.exitCode !== 0) {
      service.kill('SIGKILL');
      throw new Error(`the service did not start (exit code ${service.exitCode})`);
    }
  }
  throw new Error('another Candela ran on this computer all the time');
}

/**
 * Runs `program` once and measures it in each of `situations`, one after the other.
 * @param {string} program @param {Situation[]} situations
 */
async function measure(program, situations) {
  const port = await freePort(PORT);
  const dir = mkdtempSync(join(tmpdir(), 'candela-bench-'));
  const lights = situations[0].lights;
  const fake = lights ? await wledLights(lights) : null;
  mkdirSync(join(dir, 'cfg'), { recursive: true });
  const config = join(dir, 'cfg', 'config.json');
  const counts = join(dir, 'allocs');
  const base = `http://127.0.0.1:${port}`;
  const start = () => {
    writeFileSync(config, JSON.stringify({
      updates: { check: false, auto_install: false },
      sensors: { hwmon: false },
      network_lights: fake?.lights ?? [],
    }));
    return spawn(program, ['--demo', '--no-hid', '--open-local-api', '--config', config, '--bind', `127.0.0.1:${port}`], {
      env: {
        PATH: process.env.PATH,
        HOME: process.env.HOME,
        XDG_CONFIG_HOME: join(dir, 'cfg'),
        XDG_DATA_HOME: join(dir, 'data'),
        XDG_CACHE_HOME: join(dir, 'cache'),
        XDG_STATE_HOME: join(dir, 'state'),
        ...(ALLOCS ? { LD_PRELOAD: shim, ALLOC_COUNT: counts } : {}),
      },
      stdio: 'ignore',
    });
  };
  /** @type {import('node:child_process').ChildProcess | undefined} */
  let service;
  try {
    const s = await started(start, base);
    service = s.service;
    await sleep(START_S * 1000);
    /** @type {Record<string, ReturnType<typeof look>>} */
    const out = {};
    for (const situation of situations) out[situation.key] = { ...await one(Number(service.pid), situation, base, counts), start: s.ms };
    return out;
  } finally {
    if (service) {
      const ended = new Promise((ok) => service?.once('exit', ok));
      service.kill('SIGTERM');
      await Promise.race([ended, sleep(10000).then(() => service?.kill('SIGKILL'))]);
    }
    fake?.close();
    rmSync(dir, { recursive: true, force: true });
  }
}

/** Puts the service `pid` into `situation` and measures it. @param {number} pid @param {Situation} situation @param {string} base @param {string} counts */
async function one(pid, situation, base, counts) {
  const put = await fetch(`${base}/api/scene`, { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(situation.scene) });
  if (!put.ok) throw new Error(`PUT /api/scene: ${put.status} ${await put.text()}`);
  /** @type {import('playwright-core').BrowserContext | undefined} */
  let context;
  try {
    if (situation.page) {
      context = await chromium?.newContext({ viewport: { width: 1440, height: 900 } });
      await (await context?.newPage())?.goto(`${base}/${situation.page}`, { waitUntil: 'load' });
      await sleep(2000);
    }
    await sleep(SETTLE_S * 1000);
    const devices = /** @type {{ status: { state: string } }[]} */ (await (await fetch(`${base}/api/devices`)).json());
    await sleep(200);
    const [before, allocsBefore, t0] = [threads(pid), allocations(counts), performance.now()];
    await sleep(SECONDS * 1000);
    const [after, allocsAfter, t1] = [threads(pid), allocations(counts), performance.now()];
    return look(pid, devices.filter((d) => d.status.state === 'running').length, before, after, allocsBefore, allocsAfter, (t1 - t0) / 1000);
  } finally {
    await context?.close();
  }
}

/**
 * What happened between two looks at the threads, `span` seconds apart, and the memory now.
 * @param {number} pid @param {number} devices
 * @param {Map<string, Thread>} before @param {Map<string, Thread>} after
 * @param {Map<string, { count: number, bytes: number }>} allocsBefore @param {Map<string, { count: number, bytes: number }>} allocsAfter
 * @param {number} span
 */
function look(pid, devices, before, after, allocsBefore, allocsAfter, span) {
  /** Threads of one name (the web server's workers, the devices') count together. @type {Record<string, Thread & { threads: number, allocs: number, bytes: number }>} */
  const by = {};
  for (const [tid, a] of after) {
    const b = before.get(tid) ?? { cpu: 0, waits: 0, forced: 0 };
    const [ma, mb] = [allocsAfter.get(tid), allocsBefore.get(tid)];
    const sum = (by[a.name] ??= { name: a.name, threads: 0, cpu: 0, waits: 0, forced: 0, allocs: 0, bytes: 0 });
    sum.threads += 1;
    sum.cpu += (a.cpu - b.cpu) / span;
    sum.waits += (a.waits - b.waits) / span;
    sum.forced += (a.forced - b.forced) / span;
    sum.allocs += ((ma?.count ?? 0) - (mb?.count ?? 0)) / span;
    sum.bytes += ((ma?.bytes ?? 0) - (mb?.bytes ?? 0)) / span;
  }
  const memory = readFileSync(`/proc/${pid}/smaps_rollup`, 'utf8');
  const mb = (/** @type {string} */ name) => Number(new RegExp(`^${name}:\\s+(\\d+)`, 'm').exec(memory)?.[1] ?? 0) / 1024;
  return { devices, start: 0, rss: mb('Rss'), pss: mb('Pss'), anon: mb('Anonymous'), threads: Object.values(by) };
}

/** @typedef {ReturnType<typeof look>} Result */
/** @type {Record<string, Record<string, Result[]>>} */
const results = {};
const median = (/** @type {number[]} */ v) => { const s = [...v].sort((a, b) => a - b); return s.length % 2 ? s[(s.length - 1) / 2] : (s[s.length / 2 - 1] + s[s.length / 2]) / 2; };
const spread = (/** @type {number[]} */ v, digits = 1) => `${median(v).toFixed(digits)} (${Math.min(...v).toFixed(digits)}–${Math.max(...v).toFixed(digits)})`;
const total = (/** @type {Result} */ r, /** @type {'cpu' | 'waits' | 'forced' | 'allocs' | 'bytes'} */ k) => r.threads.reduce((sum, t) => sum + t[k], 0);

try {
  for (const s of SITUATIONS) results[s.key] = Object.fromEntries(programs.map((p) => [p, []]));
  // One service goes through all situations with the same devices.
  const groups = [SITUATIONS.filter((s) => !s.lights), SITUATIONS.filter((s) => s.lights)].filter((g) => g.length);
  for (let run = 0; run < RUNS; run++) {
    for (const group of groups) {
      // Alternating order, so none always goes first.
      for (const p of run % 2 ? [...programs].reverse() : programs) {
        for (const [key, r] of Object.entries(await measure(p, group))) results[key][p].push(r);
      }
    }
  }
  for (const s of SITUATIONS) {
    for (const p of programs) {
      const all = results[s.key][p];
      console.log(`\n## ${s.name} (${all[0].devices} devices): ${p}`);
      console.log(`CPU ${spread(all.map((r) => total(r, 'cpu')), 2)} ms/s · wake-ups ${spread(all.map((r) => total(r, 'waits')))} /s · forced ${spread(all.map((r) => total(r, 'forced')))} /s`
        + (ALLOCS ? ` · allocations ${spread(all.map((r) => total(r, 'allocs')), 0)} /s, ${spread(all.map((r) => total(r, 'bytes') / 1024), 0)} KB/s` : ''));
      console.log(`PSS ${spread(all.map((r) => r.pss))} MB · its own data ${spread(all.map((r) => r.anon))} MB · RSS ${spread(all.map((r) => r.rss))} MB · answers after ${spread(all.map((r) => r.start), 0)} ms`);
      const names = [...new Set(all.flatMap((r) => r.threads.map((t) => t.name)))];
      const rows = names.map((name) => {
        const each = all.map((r) => r.threads.find((t) => t.name === name) ?? { threads: 0, cpu: 0, waits: 0, forced: 0, allocs: 0, bytes: 0 });
        return { name, threads: median(each.map((t) => t.threads)), cpu: median(each.map((t) => t.cpu)), waits: median(each.map((t) => t.waits)), allocs: median(each.map((t) => t.allocs)), kb: median(each.map((t) => t.bytes / 1024)) };
      }).filter((r) => r.cpu >= 0.005 || r.waits >= 0.05).sort((a, b) => b.cpu - a.cpu || b.waits - a.waits);
      for (const r of rows) {
        console.log(`  ${r.name.padEnd(16)} ×${String(r.threads).padEnd(3)} ${r.cpu.toFixed(2).padStart(7)} ms/s ${r.waits.toFixed(1).padStart(8)} wake-ups/s${ALLOCS ? ` ${r.allocs.toFixed(0).padStart(8)} allocs/s ${r.kb.toFixed(0).padStart(7)} KB/s` : ''}`);
      }
    }
  }
} finally {
  await chromium?.close();
  if (shim) rmSync(dirname(shim), { recursive: true, force: true });
  const file = opt('json');
  if (file) writeFileSync(resolve(process.env.INIT_CWD ?? '.', file), JSON.stringify({ seconds: SECONDS, runs: RUNS, results }, null, 1));
}
