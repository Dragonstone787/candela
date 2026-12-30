#!/usr/bin/env node
// Makes the pictures of the documentation (docs/images/), light and dark, from
// Candela's demo: only made-up devices, and nothing of the computer it runs on.
//
// It starts a Candela of its own with an empty settings folder (--demo --no-hid,
// updates off) and the tutorial's pretend game, walks through the website in a
// headless Chromium and stops both again. Only one Candela can run on a computer:
// quit yours first.
//
// Usage: node scripts/docs-pictures.mjs [--candela PROGRAM] [NAME ...]
//   --candela   the program to take the pictures of; else target/release/candela,
//               else target/debug/candela. The website comes from web/.
//   NAME        only these pictures; else all of them
// Needs playwright-core and a Chromium headless shell, found as the browser tests
// find them (web/test/browser/harness.js), and python3 for the pretend game.

import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { findChromium, findPlaywright, missing } from '../web/test/browser/harness.js';
import { pretendSteam } from './docs-pictures-guide-rest.mjs';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const OUT = join(ROOT, 'docs/images');
const GAME = join(ROOT, 'docs/develop/games/examples');
const MOST_BYTES = 200_000;

/**
 * The pictures, in the order of a walk through the website: a later one builds on
 * what an earlier one did. `go` brings the page to the right state (also run when
 * only another picture is asked for; with `after`, only for those that name it
 * there). `clip` is the part to show, or `rect` in pixels, else all of the page.
 * @type {{ name: string, width: number, height: number, go: (c: any) => Promise<void>, clip?: string, rect?: (page: any) => Promise<any>, after?: string[] }[]}
 */
const PICTURES = [
  {
    name: 'lighting', width: 1500, height: 860,
    go: async ({ page, open }) => {
      await open('lighting');
      await page.getByRole('button', { name: 'Names', exact: true }).waitFor();
    },
  },
  {
    // docs/develop/games/adapter-tutorial.md, step 3: right after "Create".
    name: 'tutorial-new', width: 1100, height: 690,
    go: async ({ page, open }) => {
      await open('games');
      await page.getByRole('button', { name: /^More: games of your own/ }).click();
      await page.getByText('Add a game of your own…').click();
      await page.fill('dialog[open] input[placeholder="my_game"]', 'lantern_rally');
      await page.locator('dialog[open] [data-role="url"] input').first().fill('http://127.0.0.1:8123/state');
      await page.getByRole('button', { name: 'Create', exact: true }).click();
      await page.getByText('In a match').first().waitFor();
      await page.getByText('No values right now').first().waitFor();
    },
  },
  {
    // Step 9: the finished adapter, with "Recommended" chosen.
    name: 'tutorial-looks', width: 900, height: 1400, clip: '.grx',
    go: async ({ page, api, open }) => {
      const adapter = JSON.parse(await readFile(join(GAME, 'lantern_rally.json'), 'utf8'));
      await api('PUT', '/api/adapters/lantern_rally', adapter);
      await open('games/lantern_rally');
      await page.click('.grx-pack[data-pack="recommended"]');
      await page.waitForTimeout(1000);
    },
  },
];

// More lists, one file each beside this one, with their `pictures` made after these, in
// the order of the files' names.
const HERE = fileURLToPath(new URL('.', import.meta.url));
for (const file of (await readdir(HERE)).filter((f) => /^docs-pictures-.+\.mjs$/.test(f)).sort()) {
  PICTURES.push(...(await import(new URL(file, import.meta.url).href)).pictures);
}

const args = process.argv.slice(2);
const at = args.indexOf('--candela');
const named = at >= 0 ? args.splice(at, 2)[1] : null;
const candela = named ?? ['target/release/candela', 'target/debug/candela'].map((p) => join(ROOT, p)).find((p) => existsSync(p));
const unknown = args.filter((a) => !PICTURES.some((p) => p.name === a));
if (unknown.length) fail(`There is no picture ${unknown.join(', ')}. There are: ${PICTURES.map((p) => p.name).join(', ')}`);
if (!candela || !existsSync(candela)) fail('Build Candela first (cargo build -p candela-daemon), or name the program with --candela.');
const why = await missing();
if (why) fail(`No browser: ${why}`);

/** @param {string} text @returns {never} */
function fail(text) {
  console.error(text);
  process.exit(1);
}

/** A free port on this computer. @returns {Promise<number>} */
function freePort() {
  return new Promise((done, failed) => {
    const server = createServer().once('error', failed).listen(0, '127.0.0.1', () => {
      const { port } = /** @type {import('node:net').AddressInfo} */ (server.address());
      server.close(() => done(port));
    });
  });
}

const home = await mkdtemp(join(tmpdir(), 'candela-pictures-'));
/** @type {import('node:child_process').ChildProcess[]} */
const programs = [];

/** Starts a program that is stopped at the end. */
function start(program, options, env = {}) {
  const child = spawn(program, options, { env: { ...process.env, ...env }, stdio: ['ignore', 'pipe', 'pipe'] });
  let said = '';
  for (const stream of [child.stdout, child.stderr]) stream.on('data', (d) => { said = (said + d).slice(-4000); });
  programs.push(child);
  return { child, said: () => said };
}

/** Asks until the answer comes, or the program that should give it has ended. */
async function answers(url, { child, said }) {
  for (let i = 0; i < 100; i += 1) {
    if (child.exitCode !== null) throw new Error(`${child.spawnfile} ended:\n${said()}`);
    try {
      if ((await fetch(url)).ok) return;
    } catch { /* not yet */ }
    await new Promise((r) => setTimeout(r, 200));
  }
  throw new Error(`${url} doesn't answer:\n${said()}`);
}

/** A screenshot as WebP, which the browser itself can write. */
async function webp(blank, png) {
  return Buffer.from(await blank.evaluate(async (data) => {
    const picture = await createImageBitmap(await (await fetch(`data:image/png;base64,${data}`)).blob());
    const canvas = new OffscreenCanvas(picture.width, picture.height);
    canvas.getContext('2d').drawImage(picture, 0, 0);
    const blob = await canvas.convertToBlob({ type: 'image/webp', quality: 0.9 });
    const bytes = new Uint8Array(await blob.arrayBuffer());
    let text = '';
    for (const b of bytes) text += String.fromCharCode(b);
    return btoa(text);
  }, png.toString('base64')), 'base64');
}

let browser;
try {
  const port = await freePort();
  const base = `http://127.0.0.1:${port}`;
  // This computer's own sensors stay out of the pictures; the demo's are left.
  await writeFile(join(home, 'config.json'), JSON.stringify({
    updates: { check: false, auto_install: false },
    sensors: { hwmon: false, nvml: false, gpu_counters: false, system: false, pawnio_cpu: false, superio: false, asus_power: false, hwinfo: false },
  }));
  const folders = Object.fromEntries(['CONFIG', 'DATA', 'CACHE', 'STATE'].map((n) => [`XDG_${n}_HOME`, join(home, n.toLowerCase())]));
  // A home folder of its own too, with pretend games: nothing of this computer's shows.
  await pretendSteam(home);
  const service = start(candela, ['--demo', '--no-hid', '--open-local-api', '--config', join(home, 'config.json'),
    '--bind', `127.0.0.1:${port}`, '--web-dir', join(ROOT, 'web')], { HOME: home, ...folders, CANDELA_DEMO_GPUS: 'none' });
  const game = start('python3', [join(GAME, 'pretend_game.py')]);
  await Promise.all([answers(`${base}/api/status`, service), answers('http://127.0.0.1:8123/state', game)]);

  const api = async (method, path, body) => {
    const answer = await fetch(base + path, { method, headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
    if (!answer.ok) throw new Error(`${method} ${path}: ${answer.status} ${await answer.text()}`);
  };
  const playwright = await findPlaywright();
  browser = await playwright.chromium.launch({ executablePath: findChromium() });
  const context = await browser.newContext({ locale: 'en-GB', deviceScaleFactor: 1.5, reducedMotion: 'reduce' });
  const page = await context.newPage();
  const blank = await context.newPage();
  const open = async (route) => {
    await page.goto(`${base}/#/${route}`);
    await page.waitForTimeout(2500);
  };
  await mkdir(join(OUT, 'guide'), { recursive: true });
  const wanted = PICTURES.filter((p) => !args.length || args.includes(p.name));
  for (const picture of PICTURES) {
    if (picture.after && !wanted.some((w) => w === picture || w.after?.includes(picture.name))) continue;
    await page.setViewportSize({ width: picture.width, height: picture.height });
    await picture.go({ page, api, open });
    if (args.length && !args.includes(picture.name)) continue;
    for (const scheme of /** @type {const} */ (['light', 'dark'])) {
      await page.emulateMedia({ colorScheme: scheme });
      await page.waitForTimeout(700);
      const png = picture.rect ? await page.screenshot({ clip: await picture.rect(page) })
        : await (picture.clip ? page.locator(picture.clip).first() : page).screenshot();
      const bytes = await webp(blank, png);
      if (bytes.length > MOST_BYTES) throw new Error(`${picture.name} (${scheme}) has ${bytes.length} bytes; ${MOST_BYTES} is the most. Show less of the page.`);
      await writeFile(join(OUT, `${picture.name}-${scheme}.webp`), bytes);
      console.log(`docs/images/${picture.name}-${scheme}.webp  ${Math.round(bytes.length / 1000)} KB`);
    }
  }
} catch (e) {
  console.error(e instanceof Error ? e.message : e);
  process.exitCode = 1;
} finally {
  await browser?.close();
  for (const child of programs) {
    if (child.exitCode !== null) continue;
    const ended = new Promise((r) => child.once('exit', r));
    child.kill('SIGTERM');
    await ended;
  }
  await rm(home, { recursive: true, force: true });
}
