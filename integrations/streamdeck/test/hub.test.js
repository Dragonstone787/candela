import assert from 'node:assert/strict';
import test from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';
import { Hub } from '../src/hub.js';

/** Candela as the hub sees it: answers, or fails while `down`. */
function fakeApi() {
  const api = {
    down: false,
    calls: [],
    view: { lighting: true, brightness: 0.6, profile: 'Calm', profiles: ['Calm', 'Gaming'], cooling: 'quiet', cooling_profiles: [] },
    async call(method, path, body) {
      api.calls.push({ method, path, body });
      if (api.down) throw new Error('connect ECONNREFUSED 127.0.0.1:7733');
      if (method === 'POST') {
        if (body.action === 'lighting_toggle') api.view = { ...api.view, lighting: !api.view.lighting, brightness: api.view.lighting ? 0 : 0.6 };
        if (body.action === 'brightness') api.view = { ...api.view, lighting: body.value > 0, brightness: body.value };
        if (body.action === 'profile') throw Object.assign(new Error(`no profile ${body.name}`), { status: 404 });
        return { ...api.view };
      }
      if (path === '/api/quick/sensors') return { sensors: [{ name: 'cpu.temp', label: 'CPU', group: 'Common', unit: '°C', text: '54 °C' }] };
      const sensors = new URL(path, 'http://x').searchParams.get('sensors');
      return sensors ? { ...api.view, sensors: sensors.split(',').map((name) => ({ name, label: 'CPU', value: 54, unit: '°C', text: '54 °C' })) } : { ...api.view };
    },
  };
  return api;
}

/** A key or dial as the SDK gives it: what was drawn on it. */
function fakeAction() {
  const a = {
    images: [],
    feedback: [],
    alerts: 0,
    setImage: async (url) => {
      a.images.push(decodeURIComponent(url.split(',')[1]));
    },
    setFeedback: async (f) => {
      a.feedback.push(f);
    },
    showAlert: async () => {
      a.alerts += 1;
    },
    /** The words the key shows now (its text, without the SVG). */
    last: () => (a.images.at(-1) ?? '').replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ').trim(),
  };
  return a;
}

test('keys show Candela’s state, and what a press changed, on every key', async (t) => {
  const api = fakeApi();
  const hub = new Hub(api, { pollMs: 60_000 });
  t.after(() => hub.stop());
  const light = fakeAction();
  const bright = fakeAction();
  hub.appear('k1', 'lighting', light, {}, false);
  // Drawn at once, before Candela answers.
  assert.equal(light.last(), 'LIGHTING Not running');
  await hub.refresh();
  hub.appear('k2', 'brightness', bright, { mode: 'down' }, false);
  await hub.reading;
  assert.match(light.last(), /\bOn\b/);
  assert.match(bright.last(), /60 %/);

  await hub.press('k1');
  assert.deepEqual(api.calls.at(-1), { method: 'POST', path: '/api/quick', body: { action: 'lighting_toggle' } });
  assert.match(light.last(), /\bOff\b/);
  assert.match(bright.last(), /\bOff\b/);

  // The same picture isn't sent again.
  const before = light.images.length;
  await hub.refresh();
  assert.equal(light.images.length, before);
});

test('value keys ask for their values, and keep them across a press', async (t) => {
  const api = fakeApi();
  const hub = new Hub(api, { pollMs: 60_000 });
  t.after(() => hub.stop());
  const temp = fakeAction();
  const light = fakeAction();
  hub.appear('v1', 'value', temp, { sensor: 'cpu.temp' }, false);
  hub.appear('k1', 'lighting', light, {}, false);
  await hub.reading;
  await hub.refresh();
  assert.equal(api.calls.at(-1)?.path, '/api/quick?sensors=cpu.temp');
  assert.match(temp.last(), /54 °C/);
  assert.match(temp.last(), /\bCPU\b/);

  await hub.press('k1');
  assert.match(temp.last(), /54 °C/, 'a press answers without values');
  // Pressing a value key reads it again.
  const calls = api.calls.length;
  await hub.press('v1');
  assert.equal(api.calls.length, calls + 1);
  assert.equal(api.calls.at(-1)?.method, 'GET');
});

test('a failed press shows the alert; keys say when Candela is gone', async (t) => {
  const api = fakeApi();
  const hub = new Hub(api, { pollMs: 60_000, awayPollMs: 60_000 });
  t.after(() => hub.stop());
  const pick = fakeAction();
  hub.appear('p1', 'profile', pick, { mode: 'pick', name: 'Gone' }, false);
  await hub.reading;
  await hub.press('p1');
  assert.equal(pick.alerts, 1);

  api.down = true;
  await hub.refresh();
  assert.equal(pick.last(), 'PROFILE Not running');
  await hub.press('p1');
  assert.equal(pick.alerts, 2);
});

test('a dial turns the brightness and is pressed for on and off', async (t) => {
  const api = fakeApi();
  const hub = new Hub(api, { pollMs: 60_000 });
  t.after(() => hub.stop());
  const dial = fakeAction();
  hub.appear('d1', 'brightness', dial, {}, true);
  await hub.reading;
  assert.deepEqual(dial.feedback.at(-1), { title: 'Brightness', value: '60 %', indicator: { value: 60 } });
  assert.equal(dial.images.length, 0, 'a dial gets its touch strip, not a key picture');

  await hub.rotate('d1', 2);
  assert.deepEqual(api.calls.at(-1)?.body, { action: 'brightness', value: 0.7 });
  assert.deepEqual(dial.feedback.at(-1), { title: 'Brightness', value: '70 %', indicator: { value: 70 } });
  await hub.dialPress('d1');
  assert.deepEqual(api.calls.at(-1)?.body, { action: 'lighting_toggle' });
  assert.equal(dial.feedback.at(-1)?.value, 'Off');

  // Without Candela, turning only shows the alert.
  api.down = true;
  await hub.refresh();
  const calls = api.calls.length;
  await hub.rotate('d1', 1);
  assert.equal(api.calls.length, calls);
  assert.equal(dial.alerts, 1);
});

test('Candela is read only while a key is in view', async () => {
  const api = fakeApi();
  const hub = new Hub(api, { pollMs: 20, awayPollMs: 20 });
  const reads = () => api.calls.filter((c) => c.method === 'GET').length;
  await sleep(60);
  assert.equal(reads(), 0, 'nothing runs without keys');

  hub.appear('k1', 'lighting', fakeAction(), {}, false);
  await sleep(120);
  assert.ok(reads() >= 3, `read ${reads()} times`);

  hub.disappear('k1');
  await hub.reading;
  const after = reads();
  await sleep(80);
  assert.equal(reads(), after, 'no reads once no key is in view');
  assert.equal(hub.timer, null);
});

test('the property inspector gets the profiles, cooling profiles and values', async () => {
  const api = fakeApi();
  const hub = new Hub(api);
  const got = await hub.choices({ problem: '' });
  assert.equal(got.found, true);
  assert.deepEqual(got.profiles, ['Calm', 'Gaming']);
  assert.equal(got.sensors[0].name, 'cpu.temp');

  api.down = true;
  const away = await hub.choices({ problem: 'Candela isn’t running' });
  assert.deepEqual(away, { found: false, problem: 'Candela isn’t running', profiles: [], cooling: [], sensors: [] });
});

/** Candela answering only when the test says so: each request waits in `pending`. */
function slowApi() {
  const api = {
    pending: [],
    posts: [],
    call(method, path, body) {
      if (method === 'POST') api.posts.push(body);
      return new Promise((resolve) => api.pending.push({ method, path, body, resolve }));
    },
    /** Answers the oldest request waiting with `view`. */
    answer(view) {
      api.pending.shift().resolve(view);
      return sleep(0);
    },
  };
  return api;
}

const VIEW = { lighting: true, brightness: 0.6, profile: 'Calm', profiles: ['Calm'], cooling: null, cooling_profiles: [] };

test('a dial turned fast sends one request at a time, the latest brightness', async (t) => {
  const api = slowApi();
  const hub = new Hub(api, { pollMs: 60_000 });
  t.after(() => hub.stop());
  const dial = fakeAction();
  hub.appear('d1', 'brightness', dial, {}, true);
  await api.answer(VIEW);
  // Three steps before Candela answers the first.
  const turning = [hub.rotate('d1', 1), hub.rotate('d1', 1), hub.rotate('d1', 1)];
  await sleep(0);
  assert.deepEqual(api.posts, [{ action: 'brightness', value: 0.65 }]);
  await api.answer({ ...VIEW, brightness: 0.65 });
  await sleep(0);
  // The two steps since, in one request, counted from 65 %.
  assert.deepEqual(api.posts.at(-1), { action: 'brightness', value: 0.75 });
  assert.equal(api.posts.length, 2);
  await api.answer({ ...VIEW, brightness: 0.75 });
  await Promise.all(turning);
  assert.equal(dial.feedback.at(-1)?.value, '75 %');
  assert.equal(hub.dial.target, null);
});

test('a read that overlapped a press doesn’t bring the old state back', async (t) => {
  const api = slowApi();
  const hub = new Hub(api, { pollMs: 60_000 });
  t.after(() => hub.stop());
  const light = fakeAction();
  hub.appear('k1', 'lighting', light, {}, false);
  await api.answer(VIEW);
  assert.match(light.last(), /\bOn\b/);

  // A read starts; then the key is pressed, and Candela answers the press first.
  const reading = hub.refresh();
  const pressed = hub.press('k1');
  await sleep(0);
  const [read, post] = api.pending.splice(0, 2);
  assert.equal(read.method, 'GET');
  assert.equal(post.method, 'POST');
  post.resolve({ ...VIEW, lighting: false, brightness: 0 });
  await pressed;
  assert.match(light.last(), /\bOff\b/);
  // The read's answer, from before the press, isn't shown.
  read.resolve(VIEW);
  await reading;
  assert.match(light.last(), /\bOff\b/);
});
