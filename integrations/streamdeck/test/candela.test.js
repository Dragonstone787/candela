import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile, mkdir } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { ApiError, Candela, answeredBy, instancePath, parseAddress, parseInstance, proofOf, readToken, tokenPathFor } from '../src/candela.js';
import { fakeCandela } from './fake-candela.js';

/** A folder for an instance file, removed after the test. */
async function scratch(t) {
  const dir = await mkdtemp(path.join(os.tmpdir(), 'candela-sd-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'candela', 'instance.json');
  await mkdir(path.dirname(file));
  return file;
}

test('the instance file is where Candela writes it', () => {
  assert.equal(
    instancePath({ LOCALAPPDATA: 'C:\\Users\\ana\\AppData\\Local' }, 'win32', 'C:\\Users\\ana'),
    'C:\\Users\\ana\\AppData\\Local\\candela\\instance.json',
  );
  assert.equal(instancePath({}, 'win32', 'C:\\Users\\ana'), 'C:\\Users\\ana\\AppData\\Local\\candela\\instance.json');
  assert.equal(instancePath({ XDG_DATA_HOME: '/data' }, 'linux', '/home/ana'), '/data/candela/instance.json');
  // A relative XDG folder doesn't count (as for Candela).
  assert.equal(instancePath({ XDG_DATA_HOME: 'data' }, 'linux', '/home/ana'), '/home/ana/.local/share/candela/instance.json');
  assert.equal(instancePath({}, 'darwin', '/Users/ana'), '/Users/ana/Library/Application Support/candela/instance.json');
});

test('addresses are an IP address or localhost, with a port', () => {
  assert.deepEqual(parseAddress('127.0.0.1:7733'), { host: '127.0.0.1', port: 7733 });
  assert.deepEqual(parseAddress(' localhost:7734 '), { host: '127.0.0.1', port: 7734 });
  assert.deepEqual(parseAddress('[::1]:7735'), { host: '::1', port: 7735 });
  assert.deepEqual(parseAddress('192.168.1.20:7733'), { host: '192.168.1.20', port: 7733 });
  for (const bad of ['', '127.0.0.1', ':7733', 'candela.lan:7733', '0.0.0.0:7733', '[::]:7733', '127.0.0.1:0', '127.0.0.1:70000', '::1:7733', null]) {
    assert.equal(parseAddress(bad), null, String(bad));
  }
});

test('the instance file is read as Candela reads it', () => {
  assert.deepEqual(parseInstance('{"id": " abc ", "pid": 12, "addr": "127.0.0.1:7734", "port": 7734, "secret": "s3"}'), {
    id: 'abc',
    target: { host: '127.0.0.1', port: 7734 },
    secret: 's3',
  });
  assert.deepEqual(parseInstance('{"id": "abc", "pid": 12, "addr": "127.0.0.1:7733"}')?.secret, null);
  for (const text of [
    '{}',
    'not json',
    '{"id": "", "pid": 1, "addr": "127.0.0.1:7733"}',
    '{"id": "x", "pid": -1, "addr": "127.0.0.1:7733"}',
    '{"id": "x", "pid": 1, "addr": "nowhere"}',
    '{"id": "x", "pid": 1, "addr": "0.0.0.0:7733"}',
    '{"id": "x", "pid": 1, "addr": "127.0.0.1:0"}',
    '{"id": "x", "pid": 1}',
    '{"id": "x", "pid": 1, "addr": "127.0.0.1:7733", "secret": 5}',
    '{"id": "x", "pid": 1, "addr": "127.0.0.1:7733", "secret": " "}',
  ]) {
    assert.equal(parseInstance(text), null, text);
  }
});

test('the proof is the same HMAC-SHA256 Candela makes', () => {
  // The secret and nonce of Candela's own test (instance_file.rs).
  const secret = '0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0';
  assert.equal(proofOf(secret, '0011'), '5621ea4a682078d7a073c25bb2b2cb9af48f3188cac05e23f7b1c1f27f296928');
  const me = { id: 'me', target: { host: '127.0.0.1', port: 7733 }, secret };
  assert.ok(answeredBy(me, { instance: 'me', proof: proofOf(secret, '0011') }, '0011'));
  // The id alone proves nothing; nor a proof for another nonce or secret.
  assert.ok(!answeredBy(me, { instance: 'me' }, '0011'));
  assert.ok(!answeredBy(me, { instance: 'me', proof: proofOf(secret, '0012') }, '0011'));
  assert.ok(!answeredBy(me, { instance: 'me', proof: proofOf('another', '0011') }, '0011'));
  assert.ok(!answeredBy(me, { instance: 'me', proof: proofOf(secret, '0011').toUpperCase() }, '0011'));
  assert.ok(!answeredBy(me, { instance: 'them', proof: proofOf(secret, '0011') }, '0011'));
  assert.ok(!answeredBy(me, null, '0011'));
  // A file without a secret (an older Candela): its id, as before.
  assert.ok(answeredBy({ ...me, secret: null }, { instance: 'me' }, '0011'));
});

test('Candela is found through its instance file, and only when it proves it', async (t) => {
  const file = await scratch(t);
  const pc = await fakeCandela();
  t.after(() => pc.close());
  await writeFile(file, pc.instanceFile());

  const candela = new Candela({ file });
  const { instance, ...where } = /** @type {any} */ (await candela.find());
  assert.deepEqual(where, { host: '127.0.0.1', port: pc.port, how: 'file' });
  assert.equal(instance.id, 'instance-1', 'kept for the proofs to come');
  const view = await candela.call('GET', '/api/quick');
  assert.equal(view.profile, 'Calm');
  // Like curl or the tray app: nothing that marks a web page.
  for (const r of pc.requests) {
    assert.equal(r.headers.origin, undefined);
    assert.equal(r.headers['sec-fetch-site'], undefined);
  }
  const status = pc.requests.find((r) => r.path === '/api/status');
  assert.match(status?.query.get('nonce') ?? '', /^[0-9a-f]{32}$/);

  // Another program (or another account's Candela) on the port the file names.
  const impostor = await fakeCandela({ secret: 'not the one' });
  t.after(() => impostor.close());
  await writeFile(file, impostor.instanceFile().replace('not the one', 'secret-1'));
  const fooled = new Candela({ file });
  assert.equal(await fooled.find(), null);
  assert.equal(fooled.problem, 'Candela isn’t running');
});

test('without the file, only an address the user set is used', async (t) => {
  const file = await scratch(t);
  const pc = await fakeCandela();
  t.after(() => pc.close());

  const none = new Candela({ file });
  assert.equal(await none.find(), null);
  assert.match(none.problem, /has never run for this Windows account/);

  let address = `127.0.0.1:${pc.port}`;
  const set = new Candela({ file, address: () => address });
  assert.deepEqual(await set.find(), { host: '127.0.0.1', port: pc.port, how: 'address' });

  address = `192.168.1.20:${pc.port}`;
  set.forget();
  assert.equal(await set.find(), null);
  assert.match(set.problem, /isn’t an address on this PC/);

  address = '127.0.0.1:1';
  assert.equal(await set.find(), null);
  assert.equal(set.problem, 'Candela doesn’t answer at 127.0.0.1:1');
});

test('after Candela restarts on another port, it is found again', async (t) => {
  const file = await scratch(t);
  const first = await fakeCandela({ id: 'run-1', secret: 'a' });
  await writeFile(file, first.instanceFile());
  const candela = new Candela({ file });
  assert.equal((await candela.call('GET', '/api/quick')).profile, 'Calm');
  await first.close();

  const second = await fakeCandela({ id: 'run-2', secret: 'b' });
  t.after(() => second.close());
  await writeFile(file, second.instanceFile());
  // The request to the old port fails and forgets it; the next one finds the new.
  await assert.rejects(candela.call('GET', '/api/quick'));
  assert.equal(candela.target, null);
  await candela.call('POST', '/api/quick', { action: 'profile_next' });
  assert.equal(candela.target?.port, second.port);
  assert.equal(second.state.profile, 'Gaming');
});

test('Candela refusing a request keeps the address and says why', async (t) => {
  const file = await scratch(t);
  const pc = await fakeCandela();
  t.after(() => pc.close());
  await writeFile(file, pc.instanceFile());
  const candela = new Candela({ file });
  await assert.rejects(candela.call('POST', '/api/quick', { action: 'profile', name: 'Nope' }), (e) => {
    assert.ok(e instanceof ApiError);
    assert.equal(e.status, 404);
    assert.equal(e.message, 'no profile Nope');
    return true;
  });
  assert.ok(candela.target);
});

const TOKEN = '5f0c1d2e3a4b59687786a5b4c3d2e1f05f0c1d2e3a4b59687786a5b4c3d2e1f0';

test('the local token is read from its file next to the instance file', async (t) => {
  const file = await scratch(t);
  const tokenFile = tokenPathFor(file);
  assert.equal(tokenFile, path.join(path.dirname(file), 'local-token.txt'));
  assert.equal(await readToken(tokenFile), null);
  await writeFile(tokenFile, `${TOKEN}\n`);
  assert.equal(await readToken(tokenFile), TOKEN);
  await writeFile(tokenFile, 'damaged');
  assert.equal(await readToken(tokenFile), null);
});

test('a program that took the port after Candela ended never gets the token', async (t) => {
  const file = await scratch(t);
  const pc = await fakeCandela({ token: TOKEN });
  t.after(() => pc.close());
  await writeFile(file, pc.instanceFile());
  await writeFile(tokenPathFor(file), TOKEN);
  const candela = new Candela({ file });
  await candela.call('GET', '/api/quick');
  // Candela ended; another program on the port repeats its id, without the proof
  // or with a wrong one.
  for (const secret of [null, 'not-the-secret']) {
    const impostor = await fakeCandela({ secret });
    t.after(() => impostor.close());
    candela.target = { ...candela.target, port: impostor.port };
    await assert.rejects(candela.call('GET', '/api/quick'), /isn’t running/);
    assert.deepEqual(impostor.requests.map((r) => [r.path, r.headers.authorization]), [['/api/status', undefined]]);
    assert.equal(candela.target, null, 'looked for again next time');
    await candela.call('GET', '/api/quick');
  }
});

test('the token goes only to the Candela that proved it is this account’s', async (t) => {
  const file = await scratch(t);
  const pc = await fakeCandela({ token: TOKEN });
  t.after(() => pc.close());
  await writeFile(file, pc.instanceFile());
  await writeFile(tokenPathFor(file), TOKEN);

  const candela = new Candela({ file });
  assert.equal((await candela.call('GET', '/api/quick')).profile, 'Calm');
  const [status, proof, quick] = pc.requests;
  // The search asks without it; a fresh proof, without it too, comes right before
  // each request that carries it.
  for (const asked of [status, proof]) {
    assert.equal(asked.path, '/api/status');
    assert.equal(asked.headers.authorization, undefined);
  }
  assert.notEqual(status.query.get('nonce'), proof.query.get('nonce'));
  assert.equal(quick.headers.authorization, `Bearer ${TOKEN}`);
  // Requests that start together share one proof.
  const before = pc.requests.length;
  await Promise.all([candela.call('GET', '/api/quick'), candela.call('GET', '/api/quick/sensors')]);
  assert.deepEqual(pc.requests.slice(before).map((r) => r.path).sort(), ['/api/quick', '/api/quick/sensors', '/api/status']);

  // A new token made in Candela's Settings: read again once, and the request goes through.
  const renewed = 'ab'.repeat(32);
  pc.state.token = renewed;
  await writeFile(tokenPathFor(file), renewed);
  await candela.call('POST', '/api/quick', { action: 'profile_next' });
  assert.equal(pc.state.profile, 'Gaming');
  // Without a token it can read, Candela's refusal is said.
  pc.state.token = TOKEN;
  await writeFile(tokenPathFor(file), 'gone');
  await assert.rejects(candela.call('GET', '/api/quick'), (e) => e instanceof ApiError && e.status === 401);
  assert.ok(candela.target, 'the address stays');

  // An address the user set proves nothing: no token goes there.
  const other = await scratch(t);
  await writeFile(tokenPathFor(other), TOKEN);
  const set = new Candela({ file: other, address: () => `127.0.0.1:${pc.port}` });
  await assert.rejects(set.call('GET', '/api/quick'), (e) => e instanceof ApiError && e.status === 401);
  assert.equal(pc.requests.at(-1)?.headers.authorization, undefined);
});
