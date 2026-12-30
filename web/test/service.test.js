import { test } from 'node:test';
import assert from 'node:assert/strict';
import { idleNow, pairingLink, pairingWays, recoveryNotice, soundStatus } from '../js/lib/service.js';

test('the recovery banner says what was set aside and where the file went', () => {
  assert.equal(recoveryNotice(null), null);
  const r = recoveryNotice({
    from: 'backup', moved_to: '/home/me/.config/candela/config.broken-20261210-080735.json',
    problems: ['/home/me/.config/candela/config.json couldn’t be read (EOF) and was moved', 'the last good copy was used', ''],
  });
  assert.equal(r.title, 'Candela couldn’t read all of its settings');
  assert.deepEqual(r.problems, ['/home/me/.config/candela/config.json couldn’t be read (EOF) and was moved', 'The last good copy was used']);
  assert.deepEqual(r.lines, ['It started from the last copy that loaded correctly.', 'The file is kept as /home/me/.config/candela/config.broken-20261210-080735.json.']);
  assert.deepEqual(recoveryNotice({ from: 'defaults', moved_to: null, problems: [] }).lines, ['It started with default settings.']);
  assert.deepEqual(recoveryNotice({ from: 'file', problems: ['setting fps: no value, so the default is used'] }).lines, []);
  // A path keeps its case; words get a capital.
  assert.deepEqual(recoveryNotice({ from: 'file', problems: ['tmp-ui/config.json couldn’t be read', 'setting fps: no value', 'profile "Night", layer 3: unknown'] }).problems,
    ['tmp-ui/config.json couldn’t be read', 'Setting fps: no value', 'Profile "Night", layer 3: unknown']);
  // Dismissed per recovery: the same problems keep the key, others change it.
  const a = recoveryNotice({ from: 'file', problems: ['x'] });
  assert.equal(a.key, recoveryNotice({ from: 'file', problems: ['x'] }).key);
  assert.notEqual(a.key, recoveryNotice({ from: 'file', problems: ['y'] }).key);
});

test('the pairing link names this PC’s address when it can', () => {
  const link = '/pair?code=ABCD-EFGH';
  assert.deepEqual(pairingLink({ bind: '192.168.1.20:7733', link }), { url: 'http://192.168.1.20:7733/pair?code=ABCD-EFGH', placeholder: false });
  assert.deepEqual(pairingLink({ bind: '0.0.0.0:7733', link }, '192.168.1.20:7733'), { url: 'http://192.168.1.20:7733/pair?code=ABCD-EFGH', placeholder: false });
  assert.deepEqual(pairingLink({ bind: '0.0.0.0:7733', link }, '127.0.0.1:7733'), { url: 'http://<this PC’s address>:7733/pair?code=ABCD-EFGH', placeholder: true });
  assert.deepEqual(pairingLink({ bind: '[::]:7733', link }, 'localhost:7733').placeholder, true);
  assert.equal(pairingLink({ bind: '[fe80::1]:7734', link }).url, 'http://[fe80::1]:7734/pair?code=ABCD-EFGH');
  assert.equal(pairingLink({ bind: '[::]:7733', link }, '[fd00::5]:7733').url, 'http://[fd00::5]:7733/pair?code=ABCD-EFGH');
});

test('the ways to pair: Tailscale first while Candela answers there, the local network while it is open', () => {
  const link = '/pair?code=ABCD-EFGH';
  const at = '100.101.102.103:7734';
  const tailscale = { installed: true, on: true, connected: true, state: 'listening', address: '100.101.102.103', bind: at, error: null };
  const viaTailscale = { via: 'tailscale', url: `http://${at}/pair?code=ABCD-EFGH`, placeholder: false };
  const ways = (/** @type {any} */ p, /** @type {string} */ page = '127.0.0.1:7733') => pairingWays({ link, ...p }, page);
  // Tailscale alone, both, and as before without it (off, not installed, an older service).
  assert.deepEqual(ways({ lan: false, bind: '127.0.0.1:7734', tailscale }), [viaTailscale]);
  assert.deepEqual(ways({ lan: true, bind: '192.168.1.20:7734', tailscale }),
    [viaTailscale, { via: 'lan', url: 'http://192.168.1.20:7734/pair?code=ABCD-EFGH', placeholder: false }]);
  for (const off of [{ ...tailscale, on: false, state: 'off', address: null, bind: null }, { installed: false }, undefined]) {
    assert.deepEqual(ways({ lan: true, bind: '192.168.1.20:7734', tailscale: off }).map((w) => w.via), ['lan']);
    assert.deepEqual(ways({ lan: false, bind: '127.0.0.1:7734', tailscale: off }), []);
  }
  // Open to every address: the local one is the page's, unless that is the Tailscale one.
  const any = { lan: true, bind: '0.0.0.0:7734', tailscale };
  assert.equal(ways(any, '192.168.1.20:7734')[1].url, 'http://192.168.1.20:7734/pair?code=ABCD-EFGH');
  assert.equal(ways(any, at)[1].placeholder, true);
  // The website's address is the Tailscale one itself: one way.
  assert.deepEqual(ways({ lan: true, bind: at, tailscale }), [viaTailscale]);
  assert.equal(ways({ lan: false, bind: '[::1]:7734', tailscale: { ...tailscale, address: 'fd7a:115c:a1e0::5', bind: '[fd7a:115c:a1e0::5]:7734' } })[0].url,
    'http://[fd7a:115c:a1e0::5]:7734/pair?code=ABCD-EFGH');
  assert.deepEqual(pairingWays(null), []);
});

test('the Audio page says what Candela listens to', () => {
  const base = { settings: { enabled: true, auto_gain: true, now_playing: true }, supported: { capture: true, media: true } };
  const s = (capture, media, extra = {}) => soundStatus({ ...base, capture, media, ...extra });
  assert.equal(s({ state: 'idle' }, { state: 'idle' }).capture.text, 'Not listening: nothing uses the sound now.');
  assert.deepEqual(s({ state: 'ok', device: 'Speakers' }, { state: 'idle' }).capture, { text: 'Listening to Speakers.', kind: 'ok' });
  assert.equal(s({ state: 'silent', device: 'Speakers' }, { state: 'idle' }).capture.text, 'Listening to Speakers: nothing plays.');
  assert.equal(s({ state: 'lost', error: 'device gone' }, { state: 'idle' }).capture.kind, 'warn');
  // Several sources, one standing in for a device that isn't there; an app that isn't running.
  const mixed = s({ state: 'ok', device: 'Speakers + Microphone', notes: ['Headphones isn’t connected; listening to the default output until it is back'] }, { state: 'idle' }).capture;
  assert.equal(mixed.text, 'Listening to Speakers + Microphone.');
  assert.deepEqual(mixed.notes, ['Headphones isn’t connected; listening to the default output until it is back.']);
  assert.deepEqual(s({ state: 'lost', error: 'Spotify isn’t running; waiting for it' }, { state: 'idle' }).capture, { text: 'Spotify isn’t running; waiting for it.', kind: '' });
  assert.equal(s({ state: 'unsupported' }, { state: 'unsupported' }).capture.text, 'Not supported on this system.');
  const playing = s({ state: 'idle' }, { state: 'ok', now: { title: 'Candlelight', artist: 'The Demo Devices', playing: true, app: 'Spotify' } }).media;
  assert.deepEqual(playing, { text: 'Candlelight — The Demo Devices', kind: 'ok', detail: 'Playing · Spotify' });
  assert.equal(s({ state: 'idle' }, { state: 'ok', now: null }).media.text, 'No app is playing anything.');
  assert.equal(soundStatus({ ...base, settings: { enabled: false } }).capture.text, 'Off.');
  assert.equal(soundStatus({ ...base, settings: { enabled: true, now_playing: false } }).media.text, 'Off.');
  // Linux: nothing to listen to, except the demo's made-up song.
  const linux = { settings: base.settings, supported: { capture: false, media: false }, capture: { state: 'idle' }, media: { state: 'idle' } };
  assert.equal(soundStatus(linux).capture.text, 'Not supported on this system.');
  assert.match(soundStatus(linux, { demo: true }).capture.text, /^Demo: /);
  assert.equal(soundStatus({ ...linux, capture: { state: 'ok', backend: 'synthetic' } }, { demo: true }).capture.kind, 'ok');
});

test('the idle lighting says how bright the lights are now, and why', () => {
  assert.equal(idleNow({ dim: 1, session: { screen_off: false, locked: false } }), 'Now: full brightness.');
  assert.equal(idleNow({ dim: 0.3, session: { screen_off: true, locked: false } }), 'Now: dimmed to 30 %, because the screen is off.');
  assert.equal(idleNow({ dim: 0, session: { screen_off: true, locked: true } }), 'Now: off, because the screen is off and the PC is locked.');
  assert.equal(idleNow(null), 'Now: full brightness.');
});
