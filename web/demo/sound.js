// @ts-check
// The Audio page's part of the demo's service: the effects of each microphone and output
// and the programs' volumes, as a visitor sets them (docs/develop/api/audio-effects.md,
// audio-programs.md). There is no sound here, so the test recordings and the measuring
// are refused like everything else the demo doesn't do.

import { clamp, num } from '../js/lib/util.js';
import { round, wander } from './pc.js';

/** @typedef {import('./service.js').DemoService} DemoService */
/** What a visitor changed on a sound device. @typedef {{ enabled: boolean, settings: any, added: boolean }} Effects */
/** @typedef {'microphones' | 'outputs'} Kind */

/** The microphone the made-up PC's programs record. */
const MIC = 'demo-in-mic';

/** The same values, whatever their order. @param {any} a @param {any} b @returns {boolean} */
const same = (a, b) => (a !== null && typeof a === 'object' && b !== null && typeof b === 'object'
  ? Object.keys(a).length === Object.keys(b).length && Object.keys(a).every((k) => same(a[k], b[k])) : a === b);

/** The presets' values: the recorded devices have one each (tools/setup.js). @param {DemoService} s @param {Kind} kind @returns {Record<string, any>} */
const presets = (s, kind) => Object.fromEntries(s.recorded['/api/micfx'].is[kind].map((/** @type {any} */ d) => [d.preset, d.settings]));

/** The plugin on a device that has it: as recorded on the microphone, moving a little. @param {DemoService} s @param {Kind} kind @param {any} device */
function plugin(s, kind, { id, enabled, settings }) {
  const on = s.recorded['/api/micfx'].is.microphones.find((/** @type {any} */ m) => m.id === MIC).plugin;
  if (kind === 'outputs') return { ...on, bypassed: !enabled, channels: 2, input_gain_db: null, input_peak_db: null, latency_ms: null, noise: null, noise_health: null, processing: id === 'demo-out-speakers' };
  const used = id === MIC, gain = settings.input_gain, t = s.now(), noisy = enabled && settings.noise.mode !== 'off';
  return {
    ...on, processing: used, noise: noisy ? settings.noise.mode : 'off', noise_health: { ...on.noise_health, state: noisy ? (used ? 'working' : 'idle') : 'off' },
    input_peak_db: used ? round(on.input_peak_db + 3 * wander(t, 41, 4), 0.1) : null,
    input_gain_db: used && enabled ? round(gain.on ? (gain.auto ? gain.target_db + 26 + 0.5 * wander(t, 42, 9) : gain.db) : 0, 0.1) : null,
  };
}

/** `GET /api/micfx`. @param {DemoService} s */
export async function effects(s) {
  const d = await s.file('/api/micfx');
  for (const kind of /** @type {Kind[]} */ (['microphones', 'outputs'])) {
    const known = presets(s, kind);
    for (const device of d[kind]) {
      const { added = device.plugin.added, ...changed } = s.state.sound.effects[device.id] ?? {};
      Object.assign(device, changed);
      device.preset = Object.keys(known).find((k) => same(known[k], device.settings)) ?? null;
      if (kind === 'microphones') {
        const { mode, ...depth } = device.settings.noise;
        device.noise_strength = d.noise_strengths.find((/** @type {any} */ n) => n.mode === mode && (mode === 'off' || Object.entries(depth).every(([k, v]) => n[k] === v)))?.id ?? 'custom';
      }
      if (added) device.plugin = plugin(s, kind, device);
      else if (device.plugin.added) device.plugin = { ...d.microphones[1].plugin };
    }
  }
  return d;
}

/** Which device a change is for, as it is now. @param {DemoService} s @param {any} d  `GET /api/micfx` @param {any} body @returns {{ kind: 'input' | 'output', device: any }} */
function wanted(s, d, { microphone, output }) {
  const device = (output === undefined ? d.microphones : d.outputs).find((/** @type {any} */ x) => x.id === (output ?? microphone));
  if (!device) throw s.refuse(400, 'there is no such sound device');
  return { kind: output === undefined ? 'input' : 'output', device };
}

/** `PATCH /api/micfx`. @param {DemoService} s @param {any} body */
export async function setEffects(s, { microphone, output, preset, ...change }) {
  const d = await effects(s), { kind, device } = wanted(s, d, { microphone, output });
  if ('microphone_gain_db' in change) throw s.refuse();
  if (preset !== undefined) {
    const values = presets(s, kind === 'input' ? 'microphones' : 'outputs')[preset];
    if (!values) throw s.refuse(400, 'there is no such preset');
    device.settings = structuredClone(values);
  }
  // The page's own way to show a change before the service answers.
  const { withChange } = await import('../js/lib/micfx.js'), now = withChange(d, kind, device.id, change);
  const { enabled, settings, plugin: { added } } = [...now.microphones, ...now.outputs].find((x) => x.id === device.id);
  s.state.sound.effects[device.id] = { enabled, settings, added };
  s.changed();
  return effects(s);
}

/** `POST /api/micfx/plugin`: on the device or off it at once, as the service's own demo pretends it. @param {DemoService} s @param {any} body */
export async function setPlugin(s, { action, ...body }) {
  const { device: { id, enabled, settings } } = wanted(s, await effects(s), body);
  if (action !== 'add' && action !== 'remove') throw s.refuse();
  s.state.sound.effects[id] = { enabled, settings, added: action === 'add' };
  s.changed();
  return { ...await effects(s), job: { ...body, action, result: 'done', message: 'Done' } };
}

/** `GET /api/micfx/listeners`: the programs record the one microphone. @param {DemoService} s @param {string | null} id */
export function listeners(s, id) {
  const d = structuredClone(s.recorded[`/api/micfx/listeners?microphone=${MIC}`].is), at = s.state.sound.effects[MIC];
  if (id !== MIC) return { ...d, microphone: id, programs: [], elsewhere: [] };
  const through = at?.added === false ? 'no_plugin' : at?.enabled === false ? 'effects_off' : 'effects';
  for (const p of d.programs) p.through = through;
  return d;
}

/** `GET /api/audio/apps`. @param {DemoService} s */
export async function programs(s) {
  const d = await s.file('/api/audio/apps');
  for (const p of d.programs) { const set = s.state.sound.programs[p.exe]; if (set) Object.assign(p, set, { heard: set.volume }); }
  return d;
}

/** `PATCH /api/audio/apps/{exe}`: how loud a program is; its output and its tag need a PC. @param {DemoService} s @param {string} exe @param {any} body */
export async function setProgram(s, exe, body) {
  const find = async () => (await programs(s)).programs.find((/** @type {any} */ x) => x.exe === exe), p = await find();
  if (!p) throw s.refuse(409, 'the program has no sound open');
  if (Object.keys(body).some((k) => k !== 'volume' && k !== 'muted')) throw s.refuse();
  s.state.sound.programs[exe] = { volume: clamp(num(body.volume, p.volume), 0, 1), muted: typeof body.muted === 'boolean' ? body.muted : p.muted };
  s.changed();
  return { ok: true, program: await find() };
}
