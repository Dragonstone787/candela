// @ts-check
// How the demo's Candela is set up before it is recorded: what a person would have
// clicked together after a while. Done through the API, so the service checks it
// and the recording holds what it made of it.

import { HARDWARE } from '../pc.js';

/** The recorder's calls: `call(method, path, body)` gives the answer's JSON and stops the recording on an error. @typedef {(method: string, path: string, body?: unknown) => Promise<any>} Call */

const COOLANT = 'aio.coolant_temp';

/** The profiles, by name; the first one runs. @type {[string, any][]} */
export const PROFILES = [
  ['Default', {
    layers: [
      { name: 'Rainbow', effect: { type: 'rainbow_wave', speed: 0.15, scale: 1, angle: 0, saturation: 1 } },
      { name: 'Graphics card’s temperature', opacity: 1, devices: ['virtual:gpu'],
        effect: { type: 'gauge', mode: 'fill', direction: 'left_to_right', palette: 'heat', background: '#101010',
          value: { signal: 'gpu.temp', input: [30, 85], output: [0, 1], smoothing: 1 } } },
    ],
    reactions: [], devices: {},
  }],
  ['Gaming', {
    layers: [
      { name: 'Embers', effect: { type: 'fire', palette: 'fire', intensity: 1, speed: 0.8 } },
      { name: 'Keyboard', devices: ['virtual:keyboard'], effect: { type: 'solid', color: '#ff3c14' } },
    ],
    reactions: [{ event: 'wt.kill', effect: { type: 'ripple', color: '#ffbe00', duration_ms: 900 } }],
    devices: {},
  }],
  ['Music', {
    layers: [
      { name: 'Watercolour', opacity: 0.5, effect: { type: 'rainbow_wave', palette: 'pastel', flow: 0.5, scale: 0.7, speed: 0.08 } },
      { name: 'Sound', effect: { type: 'audio', mode: 'spectrum', palette: 'neon' }, blend: 'add' },
    ],
    reactions: [], devices: {},
  }],
  ['Night', {
    layers: [{ name: 'Warm', effect: { type: 'breathing', colors: ['#ff8a2a', '#ff5a1e'], period: 9, min: 0.35 } }],
    reactions: [], devices: {},
  }],
];

/** The fan curves several fans follow, and who follows them. */
const CURVES = [
  { name: 'Case fans', sensors: ['cpu.temp', 'gpu.temp'], combine: 'max',
    points: [[40, 30], [55, 42], [70, 65], [82, 100]],
    channels: [{ device: 'virtual:hub', channel: 'port1' }, { device: 'virtual:hub', channel: 'port2' }, { device: 'virtual:wireless', channel: 'fans' }] },
  { name: 'Radiator', sensors: [COOLANT], combine: 'max',
    points: [[28, 30], [33, 45], [38, 75], [42, 100]],
    channels: [{ device: 'virtual:aio', channel: 'fans' }] },
];

/** What each fan is called, and how those without a shared curve run. @type {[string, string, any][]} */
const FANS = [
  ['virtual:hub', 'port1', { label: 'Front intake' }],
  ['virtual:hub', 'port2', { label: 'Side intake' }],
  ['virtual:hub', 'port3', { label: 'Rear exhaust', mode: 'preset', preset: 'quiet' }],
  ['virtual:aio', 'pump', { mode: 'preset', preset: 'balanced' }],
  ['virtual:aio', 'fans', { label: 'Radiator' }],
  ['virtual:wireless', 'fans', { label: 'Top exhaust' }],
];

/**
 * The sound effects: each device has another preset, so the recording holds every
 * preset's values (../sound.js takes them from there). Only the microphone's are on.
 * @type {['microphone' | 'output', string, string][]}
 */
export const EFFECTS = [
  ['microphone', 'demo-in-mic', 'clean_voice'], ['microphone', 'demo-in-headset', 'broadcast'], ['microphone', 'demo-in-line', 'off'],
  ['output', 'demo-out-speakers', 'flat'], ['output', 'demo-out-headset', 'bass_boost'], ['output', 'demo-out-monitor', 'clear_voices'], ['output', 'demo-out-cable', 'night'],
];

/** @param {Call} call */
export async function setUp(call) {
  // The page whose three cards are the service's own demo cards.
  await call('PUT', '/api/modules/gpu_stability', { installed: true });
  // The game that runs on the made-up PC (clean.js says that it does).
  await call('PUT', '/api/modules/war_thunder', { installed: true });
  await call('PUT', '/api/modules/micfx', { installed: true });
  for (const [kind, device, preset] of EFFECTS) await call('PATCH', '/api/micfx', { [kind]: device, preset, enabled: device === 'demo-in-mic' });
  await call('POST', '/api/micfx/plugin', { microphone: 'demo-in-mic', action: 'add' });

  for (const [name, scene] of PROFILES) await call('PUT', `/api/profiles/${name}`, scene);
  await call('POST', `/api/profiles/${PROFILES[0][0]}/activate`);

  for (const c of CURVES) await call('POST', '/api/fans/curves', c);
  for (const [device, channel, config] of FANS) await call('PUT', `/api/fans/${encodeURIComponent(device)}/${channel}`, config);
  await call('PUT', '/api/profiles/Night/settings', { fans: { 'virtual:hub': { port1: { mode: 'preset', preset: 'quiet' }, port2: { mode: 'preset', preset: 'quiet' } } } });

  // As many pictures as it takes; it starts with ten a second.
  await call('PATCH', '/api/lcds/virtual_lcd%3Aaio', { fps: 30 });

  await call('PATCH', '/api/settings', {
    games: { war_thunder: { player_name: 'DemoPilot' }, auto_profiles: [{ enabled: true, process: 'cs2.exe', profile: 'Gaming', pause_devices: [] }] },
  });

  await call('PUT', '/api/dashboards', { version: 1, dashboards: [
    { id: 'overview', name: 'Overview', auto: true, sections: [] },
    { id: 'game', name: 'Gaming', sections: [
      { id: 'heat', title: 'Temperatures', span: 2, show: 'always', cards: [
        { id: 'cpu', type: 'gauge', w: 1, h: 2, reading: 'cpu.temp' },
        { id: 'gpu', type: 'gauge', w: 1, h: 2, reading: 'gpu.temp' },
        { id: 'coolant', type: 'stat', w: 2, h: 2, reading: COOLANT },
      ] },
      { id: 'card', title: 'Graphics card', span: 2, show: 'always', cards: [
        { id: 'power', type: 'power', w: 2, h: 2, reading: 'gpu.power' },
        { id: 'preset', type: 'gpu-preset', w: 'full', h: 1 },
      ] },
      { id: 'fans', title: 'Fans', span: 2, show: 'always', cards: [{ id: 'fans', type: 'fans', w: 'full', h: 1 }] },
    ] },
  ] });
}

/** The readings the made-up PC must have for the recording to start. */
export const EXPECTED = HARDWARE.flatMap((hw) => hw.sensors.map((x) => `lhm${x.id}`));
