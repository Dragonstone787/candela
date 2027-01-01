// @ts-check
// What Home finds in the hardware monitor (no DOM): which sensor feeds the CPU
// temperature (its name for the gauge), which piece of hardware is the graphics
// card the friendly `gpu.*` signals come from (its name, memory clock, power
// limit and fans), the memory's used and free amounts, and the 12V-2x6 pins of
// a WireView or ASUS Power Detector+. From `GET /api/signals`: its `sensors`
// say what each `sensor:<id>` signal is, its `signals` the values now.

/** @typedef {{ name: string, hardware?: string | null, label?: string, kind?: string, unit?: string }} SensorInfo */

/**
 * @typedef {{
 *   cpuTemp: { name: string, label: string } | null,
 *   gpu: { hardware: string, prefix: string } | null,
 *   gpuMemClock: string | null,
 *   gpuPowerLimit: string | null,
 *   gpuFans: string[],
 *   memUsed: string | null,
 *   memFree: string | null,
 *   pins: { hardware: string, currents: string[], voltage: string | null } | null,
 * }} Found
 */

/** The friendly signals Home shows (docs/develop/api/signals.md, Signals), and the coolant (Quick control). */
export const FRIENDLY = Object.freeze([
  'cpu.temp', 'cpu.load', 'cpu.clock', 'cpu.power', 'gpu.temp', 'gpu.hotspot', 'gpu.load', 'gpu.power',
  'gpu.power_load', 'gpu.clock', 'gpu.fan', 'mem.load', 'coolant',
]);

/** The most names one `GET /api/quick?sensors=` takes. */
export const MAX_QUICK = 32;

/** Two readings of the same value (the service rounds neither). @param {unknown} a @param {unknown} b */
const same = (a, b) => typeof a === 'number' && typeof b === 'number' && Math.abs(a - b) < 0.051;

/** A sensor's id without `sensor:` and its last part: `nvml/pci-0-27-0`. @param {string} name */
export const prefixOf = (name) => name.replace(/^sensor:/, '').replace(/\/[^/]*$/, '');

const GPU_ID = /^sensor:(nvml|d3dkmt|adl|amdgpu|nouveau|i915|xe)\//i;
const GPU_NAME = /nvidia|geforce|quadro|radeon|\brx\s?\d|\brtx\b|\bgtx\b|\barc\b|graphics|gpu/i;
const CPU_LABEL = /tctl|tdie|package|cpu|core/i;

/**
 * What Home finds in the sensors.
 * @param {SensorInfo[]} sensors @param {Record<string, number>} values
 * @returns {Found}
 */
export function findHardware(sensors, values) {
  const list = Array.isArray(sensors) ? sensors.filter((s) => s && typeof s.name === 'string') : [];
  const v = (/** @type {string} */ n) => values?.[n];

  // The CPU temperature: a temperature that reads what `cpu.temp` reads, a CPU's first.
  const temps = list.filter((s) => s.kind === 'temperature' && same(v(s.name), v('cpu.temp')));
  const cpuSensor = temps.find((s) => CPU_LABEL.test(s.label || '') && !GPU_NAME.test(s.hardware || '')) || null;

  // The graphics card `gpu.temp` reads: a GPU's temperature with the same value, else a GPU's first.
  const gpuTemps = list.filter((s) => s.kind === 'temperature' && (GPU_ID.test(s.name) || GPU_NAME.test(s.hardware || '')));
  // The driver's own readings where there are any: a power meter on the card may read the same by chance.
  const drivers = gpuTemps.filter((s) => GPU_ID.test(s.name));
  const from = drivers.length ? drivers : gpuTemps;
  const gpuSensor = from.find((s) => same(v(s.name), v('gpu.temp'))) || (typeof v('gpu.temp') === 'number' ? from[0] : null) || null;
  const gpu = gpuSensor ? { hardware: gpuSensor.hardware || '', prefix: prefixOf(gpuSensor.name) } : null;
  const onGpu = (/** @type {SensorInfo} */ s) => !!gpu && prefixOf(s.name) === gpu.prefix;
  const gpuMemClock = gpu ? list.find((s) => onGpu(s) && s.kind === 'clock' && /mem/i.test(s.label || s.name))?.name ?? null : null;
  const gpuPowerLimit = gpu ? list.find((s) => onGpu(s) && s.kind === 'power' && /limit/i.test(s.label || s.name))?.name ?? null : null;
  const gpuFans = gpu ? list.filter((s) => onGpu(s) && s.kind === 'fan').map((s) => s.name).slice(0, 4) : [];

  // Memory: used and available of the system's memory.
  const mem = list.filter((s) => s.kind === 'data' && /memory/i.test(s.hardware || '') && !/swap|virtual|vram|gpu/i.test(`${s.label} ${s.name}`));
  const memUsed = mem.find((s) => /used/i.test(s.label || s.name))?.name ?? null;
  const memFree = mem.find((s) => /avail|free/i.test(s.label || s.name))?.name ?? null;

  // The pins: a source's `pin<n>_current` readings (WireView, ASUS Power Detector+), pin by pin.
  /** @type {Map<string, { hardware: string, pins: [number, string][] }>} */
  const groups = new Map();
  for (const s of list) {
    const m = /\/pin(\d+)_current$/i.exec(s.name);
    if (!m) continue;
    const p = prefixOf(s.name);
    if (!groups.has(p)) groups.set(p, { hardware: s.hardware || '', pins: [] });
    groups.get(p)?.pins.push([Number(m[1]), s.name]);
  }
  const first = [...groups.entries()].find(([, g]) => g.pins.length >= 2);
  let pins = null;
  if (first) {
    const [p, g] = first;
    const inSource = list.filter((s) => prefixOf(s.name) === p && s.kind === 'voltage');
    const voltage = inSource.find((s) => /input/i.test(s.name))?.name ?? inSource.find((s) => !/pin\d/i.test(s.name))?.name ?? inSource[0]?.name ?? null;
    pins = { hardware: g.hardware, currents: g.pins.sort((a, b) => a[0] - b[0]).map(([, n]) => n).slice(0, 6), voltage };
  }

  return {
    cpuTemp: cpuSensor ? { name: cpuSensor.name, label: cpuSensor.label || '' } : null,
    gpu, gpuMemClock, gpuPowerLimit, gpuFans, memUsed, memFree, pins,
  };
}

/**
 * The names Home asks `GET /api/quick` for each second: the friendly signals,
 * then what `found` adds, then the readings the dashboard shows (`extra`).
 * The list may be longer than MAX_QUICK: it is asked for in parts.
 * @param {Found} found @param {Iterable<string>} [extra]
 */
export function quickNames(found, extra = []) {
  const out = [...FRIENDLY];
  const add = (/** @type {string | null | undefined} */ n) => { if (n && !out.includes(n)) out.push(n); };
  // What the whole PC draws, worked out by the service (docs/develop/api/signals.md).
  add('pc.power');
  add('pc.power_measured');
  add(found.memUsed);
  add(found.memFree);
  add(found.gpuMemClock);
  add(found.gpuPowerLimit);
  for (const n of found.gpuFans) add(n);
  for (const n of found.pins?.currents ?? []) add(n);
  add(found.pins?.voltage);
  for (const n of extra) add(n);
  return out;
}

/** @param {unknown} v @returns {v is number} */
const isNum = (v) => typeof v === 'number' && Number.isFinite(v);

/**
 * The whole PC's draw: the service's `pc.power` (a power supply's output, else the
 * processor and every graphics card, as Monitor counts it), with `rest` W for the
 * rest of the PC when no power supply measures it (`rest`: 0 then). `cpu` and `gpu`
 * are its parts where known: the cards together when counted from the parts.
 * Without `pc.power` (an older service), the processor and the first card. Null
 * without a value.
 * @param {(name: string) => number | null} value @param {number} rest
 * @returns {{ total: number, measured: boolean, cpu: number | null, gpu: number | null, rest: number } | null}
 */
export function wholePcDraw(value, rest) {
  const cpu = value('cpu.power'), gpu = value('gpu.power'), pc = value('pc.power');
  if (isNum(pc)) {
    const measured = value('pc.power_measured') === 1;
    // Added up from the parts, what isn't the processor's is the graphics cards' (all of them).
    // Nothing left over and no card that says its power: unknown, not 0.
    const over = Math.max(0, pc - (isNum(cpu) ? cpu : 0));
    const cards = measured || (gpu === null && over <= 0.5) ? gpu : over;
    return { total: measured ? pc : pc + rest, measured, cpu: isNum(cpu) ? cpu : null, gpu: isNum(cards) ? cards : null, rest: measured ? 0 : rest };
  }
  return isNum(cpu) && isNum(gpu) ? { total: cpu + gpu + rest, measured: false, cpu, gpu, rest } : null;
}

/** The readings whose history the sparklines start from (docs/develop/api/sensor-history.md, Sensor history: logged by default). */
export const LOGGED = Object.freeze(['cpu.temp', 'cpu.load', 'gpu.temp', 'gpu.power', 'gpu.clock', 'coolant']);
