// The built plugin (com.candela.sdPlugin/bin/plugin.js, `npm run build`) run as
// Stream Deck runs it, against a stand-in for Stream Deck's WebSocket and one
// for Candela's API.

import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { cp, mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { WebSocketServer } from 'ws';
import { fakeCandela } from './fake-candela.js';

const FOLDER = fileURLToPath(new URL('../com.candela.sdPlugin', import.meta.url));
const DECK = 'DECK-1';
const INFO = {
  application: { font: 'Segoe UI', language: 'en', platform: 'windows', platformVersion: '10.0.22631', version: '6.9.1.21512' },
  devicePixelRatio: 2,
  devices: [{ id: DECK, name: 'Stream Deck +', size: { columns: 4, rows: 2 }, type: 7 }],
  plugin: { uuid: 'com.candela', version: '1.0.0.0' },
};

/** The picture a `setImage` sends, as SVG text. */
const svgOf = (msg) => decodeURIComponent(String(msg.payload?.image ?? '').split(',')[1] ?? '');

/** Stream Deck's side of the connection: what the plugin sent, and waiting for it. */
function deck(server) {
  const d = {
    socket: null,
    sent: [],
    waiters: [],
    send(msg) {
      d.socket.send(JSON.stringify(msg));
    },
    /** The first message (from now on, or already sent and not taken) that `match` accepts. */
    next(match, what, ms = 8000) {
      const i = d.sent.findIndex(match);
      if (i >= 0) return Promise.resolve(d.sent.splice(i, 1)[0]);
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error(`no ${what} within ${ms} ms`)), ms);
        d.waiters.push({ match, resolve: (m) => (clearTimeout(timer), resolve(m)) });
      });
    },
  };
  server.on('connection', (socket) => {
    d.socket = socket;
    socket.on('message', (data) => {
      const msg = JSON.parse(String(data));
      const w = d.waiters.findIndex((x) => x.match(msg));
      if (w >= 0) d.waiters.splice(w, 1)[0].resolve(msg);
      else d.sent.push(msg);
    });
  });
  return d;
}

const key = (event, action, context, payload = {}) => ({
  event,
  action,
  context,
  device: DECK,
  payload: { controller: 'Keypad', coordinates: { column: 0, row: 0 }, isInMultiAction: false, settings: {}, state: 0, ...payload },
});

test('the plugin draws keys and dials from Candela and sends their presses', { timeout: 60_000 }, async (t) => {
  assert.ok(existsSync(path.join(FOLDER, 'bin', 'plugin.js')), 'build the plugin first: npm run build');
  const tmp = await mkdtemp(path.join(os.tmpdir(), 'candela-sd-'));
  t.after(() => rm(tmp, { recursive: true, force: true }));
  // Stream Deck runs the plugin in its folder, which the SDK names it after.
  const dir = path.join(tmp, 'com.candela.sdPlugin');
  await cp(FOLDER, dir, { recursive: true });

  const pc = await fakeCandela();
  t.after(() => pc.close());
  const data = path.join(tmp, 'data');
  await mkdir(path.join(data, 'candela'), { recursive: true });
  await writeFile(path.join(data, 'candela', 'instance.json'), pc.instanceFile());

  const server = new WebSocketServer({ host: '127.0.0.1', port: 0 });
  await new Promise((resolve) => server.once('listening', resolve));
  t.after(() => new Promise((resolve) => server.close(() => resolve(undefined))));
  const sd = deck(server);
  const port = /** @type {import('node:net').AddressInfo} */ (server.address()).port;

  const plugin = spawn(
    process.execPath,
    ['bin/plugin.js', '-port', String(port), '-pluginUUID', 'PLUGIN-1', '-registerEvent', 'registerPlugin', '-info', JSON.stringify(INFO)],
    { cwd: dir, env: { ...process.env, LOCALAPPDATA: data, XDG_DATA_HOME: data }, stdio: ['ignore', 'pipe', 'pipe'] },
  );
  let output = '';
  plugin.stdout.on('data', (c) => (output += c));
  plugin.stderr.on('data', (c) => (output += c));
  t.after(() => plugin.kill());
  const exited = new Promise((resolve) => plugin.once('exit', (code) => resolve(code)));
  const fail = exited.then((code) => {
    throw new Error(`the plugin ended (${code}): ${output}`);
  });
  const until = (p) => Promise.race([p, fail]);

  // It registers, then asks for its settings (none yet).
  assert.deepEqual(await until(sd.next((m) => m.event === 'registerPlugin', 'registration')), { event: 'registerPlugin', uuid: 'PLUGIN-1' });
  const ask = await until(sd.next((m) => m.event === 'getGlobalSettings', 'getGlobalSettings'));
  assert.equal(ask.context, 'PLUGIN-1');
  sd.send({ event: 'didReceiveGlobalSettings', payload: { settings: {} } });

  // A lighting key shows the lighting on; pressing it turns it off.
  sd.send(key('willAppear', 'com.candela.lighting', 'K1'));
  await until(sd.next((m) => m.event === 'setImage' && m.context === 'K1' && svgOf(m).includes('>On<'), 'a key showing On'));
  sd.send(key('keyDown', 'com.candela.lighting', 'K1'));
  await until(sd.next((m) => m.event === 'setImage' && m.context === 'K1' && svgOf(m).includes('>Off<'), 'a key showing Off'));
  assert.deepEqual(pc.requests.find((r) => r.method === 'POST')?.body, { action: 'lighting_toggle' });
  assert.equal(pc.state.brightness, 0);

  // A brightness dial shows it on the touch strip, and turning it sets it.
  sd.send(key('willAppear', 'com.candela.brightness', 'D1', { controller: 'Encoder' }));
  const strip = await until(sd.next((m) => m.event === 'setFeedback' && m.context === 'D1', 'the touch strip'));
  assert.deepEqual(strip.payload, { title: 'Brightness', value: 'Off', indicator: { value: 0 } });
  sd.send(key('dialRotate', 'com.candela.brightness', 'D1', { controller: 'Encoder', ticks: 2, pressed: false }));
  await until(sd.next((m) => m.event === 'setFeedback' && m.context === 'D1' && m.payload.value === '10 %', 'the strip at 10 %'));
  assert.equal(pc.state.brightness, 0.1);

  // A value key shows the coolant temperature.
  sd.send(key('willAppear', 'com.candela.value', 'V1', { settings: { sensor: 'coolant' } }));
  const value = await until(sd.next((m) => m.event === 'setImage' && m.context === 'V1' && svgOf(m).includes('31.5 °C'), 'the coolant on a key'));
  assert.ok(svgOf(value).includes('>COOLANT<'));
  assert.ok(pc.requests.some((r) => r.path === '/api/quick' && r.query.get('sensors') === 'coolant'));

  // The property inspector gets the choices from the plugin, which asks Candela.
  sd.send({ event: 'propertyInspectorDidAppear', action: 'com.candela.lighting', context: 'K1', device: DECK });
  sd.send({ event: 'sendToPlugin', action: 'com.candela.lighting', context: 'K1', payload: { ask: 'choices' } });
  const choices = (await until(sd.next((m) => m.event === 'sendToPropertyInspector', 'the choices'))).payload.choices;
  assert.equal(choices.found, true);
  assert.equal(choices.how, 'file');
  assert.deepEqual(choices.profiles, ['Calm', 'Gaming', 'Night']);
  assert.deepEqual(choices.cooling.map((c) => c.id), ['quiet', 'balanced', 'performance']);
  assert.equal(choices.sensors.length, 4);
  // An address on another computer isn't taken (nor saved).
  sd.send({ event: 'sendToPlugin', action: 'com.candela.lighting', context: 'K1', payload: { address: '10.0.0.5:7733' } });
  const refused = (await until(sd.next((m) => m.event === 'sendToPropertyInspector', 'the answer to an address'))).payload.choices;
  assert.match(refused.error, /address on this PC/);
  assert.ok(!sd.sent.some((m) => m.event === 'setGlobalSettings'));

  // Nothing the plugin sent to Candela looks like a web page's request.
  for (const r of pc.requests) {
    assert.equal(r.headers.origin, undefined);
    assert.equal(r.headers['sec-fetch-site'], undefined);
  }

  // With no key in view, the plugin stops reading Candela.
  for (const [action, context] of [['com.candela.lighting', 'K1'], ['com.candela.brightness', 'D1'], ['com.candela.value', 'V1']]) {
    sd.send(key('willDisappear', action, context));
  }
  await sleep(300);
  const reads = pc.requests.length;
  await sleep(2600);
  assert.equal(pc.requests.length, reads, 'no requests while no key is in view');

  plugin.kill();
  await exited;
});
