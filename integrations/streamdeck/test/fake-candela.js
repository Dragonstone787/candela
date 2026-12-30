// A stand-in for Candela's API on 127.0.0.1, with the answers the plugin reads:
// `/api/status` (with the proof of the instance file's secret), `/api/quick`
// and `/api/quick/sensors`. It keeps every request, to check what was sent. With
// a `token`, it wants it as Candela does (`Authorization: Bearer`), and its status
// says only what finds it without it.

import { createHmac } from 'node:crypto';
import http from 'node:http';

const COOLING = [
  { id: 'quiet', name: 'Quiet' },
  { id: 'balanced', name: 'Balanced' },
  { id: 'performance', name: 'Performance' },
];

const SENSORS = [
  { name: 'coolant', label: 'Coolant', group: 'Common', unit: '°C', value: 31.5, text: '31.5 °C' },
  { name: 'cpu.temp', label: 'CPU', group: 'Common', unit: '°C', value: 54, text: '54 °C', description: 'CPU temperature' },
  { name: 'gpu.load', label: 'GPU load', group: 'Common', unit: '%', value: 12, text: '12 %', description: 'GPU load' },
  { name: 'sensor:nzxt/liquid', label: 'Liquid', group: 'NZXT Kraken', unit: '°C', value: 30.9, text: '31 °C' },
];

/**
 * @param {{ id?: string, secret?: string | null, token?: string | null }} [o]
 */
export async function fakeCandela({ id = 'instance-1', secret = 'secret-1', token = null } = {}) {
  const state = {
    /** The local token it wants (null: none, as with --open-local-api). */
    token,
    brightness: 0.6,
    profile: 'Calm',
    profiles: ['Calm', 'Gaming', 'Night'],
    cooling: 'balanced',
  };
  /** @type {{ method: string, path: string, query: URLSearchParams, headers: http.IncomingHttpHeaders, body: any }[]} */
  const requests = [];

  const view = () => ({
    lighting: state.brightness > 0,
    brightness: state.brightness,
    profile: state.profile,
    profiles: state.profiles,
    cooling: state.cooling,
    cooling_profiles: COOLING,
  });

  /** Does an action as Candela would; an error message when it can't. */
  const act = (body) => {
    const step = (forward) => {
      const i = state.profiles.indexOf(state.profile);
      const n = state.profiles.length;
      state.profile = state.profiles[(i + (forward ? 1 : n - 1)) % n];
    };
    switch (body?.action) {
      case 'lighting_toggle':
        state.brightness = state.brightness > 0 ? 0 : 0.6;
        return null;
      case 'lighting_on':
        if (state.brightness === 0) state.brightness = 0.6;
        return null;
      case 'lighting_off':
        state.brightness = 0;
        return null;
      case 'brightness_up':
        state.brightness = Math.min(1, Math.round(state.brightness * 10 + 1) / 10);
        return null;
      case 'brightness_down':
        state.brightness = Math.max(0.05, Math.round(state.brightness * 10 - 1) / 10);
        return null;
      case 'brightness':
        state.brightness = body.value;
        return null;
      case 'profile_next':
        step(true);
        return null;
      case 'profile_previous':
        step(false);
        return null;
      case 'profile':
        if (!state.profiles.includes(body.name)) return [404, `no profile ${body.name}`];
        state.profile = body.name;
        return null;
      case 'cooling':
        state.cooling = body.preset;
        return null;
      case 'cooling_cycle': {
        const ids = COOLING.map((c) => c.id);
        state.cooling = ids[(ids.indexOf(state.cooling) + 1) % ids.length];
        return null;
      }
      default:
        return [422, 'unknown action'];
    }
  };

  const server = http.createServer((req, res) => {
    let text = '';
    req.on('data', (c) => {
      text += c;
    });
    req.on('end', () => {
      const url = new URL(req.url ?? '/', 'http://candela');
      let body;
      try {
        body = text ? JSON.parse(text) : null;
      } catch {
        body = text;
      }
      requests.push({ method: req.method ?? '', path: url.pathname, query: url.searchParams, headers: req.headers, body });
      const reply = (status, json) => {
        res.writeHead(status, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify(json));
      };
      const signedIn = !state.token || req.headers.authorization === `Bearer ${state.token}`;
      if (req.method === 'GET' && url.pathname === '/api/status') {
        const out = signedIn ? { uptime_s: 5, instance: id } : { uptime_s: 5, instance: id, signed_in: false };
        const nonce = url.searchParams.get('nonce');
        if (nonce && secret) out.proof = createHmac('sha256', secret).update(`candela-status:${nonce}`).digest('hex');
        return reply(200, out);
      }
      if (!signedIn) return reply(401, { error: 'sign in to Candela on this PC first', local: true });
      if (url.pathname === '/api/quick' && req.method === 'GET') {
        const v = view();
        const asked = url.searchParams.get('sensors');
        if (asked !== null) {
          v.sensors = asked
            .split(',')
            .filter(Boolean)
            .map((name) => {
              const s = SENSORS.find((x) => x.name === name);
              return s
                ? { name, signal: name, label: s.label, value: s.value, unit: s.unit, text: s.text }
                : { name, signal: name, label: name, value: null, unit: '', text: '–' };
            });
        }
        return reply(200, v);
      }
      if (url.pathname === '/api/quick' && req.method === 'POST') {
        const failed = act(body);
        return failed ? reply(failed[0], { error: failed[1] }) : reply(200, view());
      }
      if (req.method === 'GET' && url.pathname === '/api/quick/sensors') {
        return reply(200, { sensors: SENSORS.map(({ value: _v, ...rest }) => rest) });
      }
      reply(404, { error: 'not found' });
    });
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', () => resolve(undefined)));
  const address = /** @type {import('node:net').AddressInfo} */ (server.address());

  return {
    port: address.port,
    state,
    requests,
    /** The instance file Candela would write for this run. */
    instanceFile() {
      const doc = { id, pid: 4242, addr: `127.0.0.1:${address.port}`, port: address.port };
      return JSON.stringify(secret ? { ...doc, secret } : doc);
    },
    close() {
      server.closeAllConnections();
      return new Promise((resolve) => server.close(() => resolve(undefined)));
    },
  };
}
