// Sensor answers for the browser tests and the benchmark: a PC's worth of
// readings (87, like the research's measurements) and more by repeating its
// hardware (400), in the shape of GET /api/sensors (docs/develop/api/sensors.md).

/** @typedef {{ id: string, label: string, hardware: string, kind: string, unit: string, value: number, min: number, max: number, avg: number }} Reading */

const PC = [
  ['AMD Ryzen 9 7950X', [
    ['temperature', '°C', ['Core (Tctl/Tdie)', 'CCD1 (Tdie)', 'CCD2 (Tdie)', 'Package'], 55],
    ['power', 'W', ['Package', 'Core 1', 'Core 2', 'Core 3', 'Core 4', 'SoC'], 40],
    ['clock', 'MHz', ['Core 1', 'Core 2', 'Core 3', 'Core 4', 'Core 5', 'Core 6', 'Core 7', 'Core 8', 'Bus speed'], 4800],
    ['load', '%', ['CPU Total', 'Core Max', 'Core Average', 'Core 1', 'Core 2', 'Core 3', 'Core 4'], 20],
    ['voltage', 'V', ['Core (SVI2 TFN)', 'SoC (SVI2 TFN)'], 1.2],
  ]],
  ['NVIDIA GeForce RTX 4090', [
    ['temperature', '°C', ['GPU Core', 'GPU Hot Spot', 'GPU Memory Junction'], 60],
    ['power', 'W', ['GPU Package', 'GPU 16-pin'], 300],
    ['clock', 'MHz', ['GPU Core', 'GPU Memory', 'GPU Video'], 2600],
    ['load', '%', ['GPU Core', 'GPU Memory Controller', 'GPU Video Engine', 'GPU Bus'], 50],
    ['fan', 'RPM', ['GPU Fan 1', 'GPU Fan 2'], 1500],
    ['voltage', 'V', ['GPU Core'], 1.05],
    ['data', 'GB', ['GPU Memory Used', 'GPU Memory Free'], 8],
  ]],
  ['ASUS ROG CROSSHAIR X670E HERO', [
    ['temperature', '°C', ['Motherboard', 'Chipset', 'PCH', 'VRM MOS', 'CPU Socket', 'T_Sensor', 'Water In', 'Water Out'], 40],
    ['voltage', 'V', ['+12V', '+5V', '+3.3V', 'Vcore', 'VDDIO', 'VSOC', 'DRAM'], 3],
    ['fan', 'RPM', ['CPU Fan', 'CPU OPT', 'Chassis Fan 1', 'Chassis Fan 2', 'Chassis Fan 3', 'AIO Pump', 'W_PUMP+'], 1100],
  ]],
  ['Generic Memory', [
    ['temperature', '°C', ['DIMM 1', 'DIMM 2'], 42],
    ['data', 'GB', ['Memory Used', 'Memory Available', 'Virtual Memory Used'], 20],
    ['load', '%', ['Memory', 'Virtual Memory'], 40],
  ]],
  ['Samsung SSD 990 PRO 2TB', [
    ['temperature', '°C', ['Composite Temperature', 'Temperature 2'], 45],
    ['load', '%', ['Used Space', 'Read Activity', 'Write Activity', 'Total Activity'], 30],
    ['throughput', 'MB/s', ['Read Rate', 'Write Rate'], 200],
  ]],
  ['WireView Pro II', [
    ['current', 'A', ['12V-2x6 total', 'Pin 1', 'Pin 2', 'Pin 3'], 8],
    ['power', 'W', ['12V-2x6'], 350],
  ]],
];

/** The readings, about `size` of them (87 for one PC); `tick` moves their values. */
export function readings(size = 87, tick = 0) {
  /** @type {Reading[]} */
  const out = [];
  for (let copy = 0; out.length < size; copy++) {
    for (const [hardware, kinds] of PC) {
      for (const [kind, unit, labels, base] of kinds) {
        labels.forEach((label, i) => {
          if (out.length >= size) return;
          const id = `${copy}/${hardware}/${kind}/${label}`.toLowerCase().replace(/[^a-z0-9/]+/g, '_');
          // Three in four readings change at every answer, like a real PC's.
          const still = (i + copy) % 4 === 3;
          const wave = still ? 0 : Math.sin((tick + i * 7 + copy * 3) / 5);
          const value = Math.round((base * (1 + 0.1 * wave)) * 100) / 100;
          out.push({ id, label, hardware: copy ? `${hardware} #${copy + 1}` : hardware, kind, unit, value, min: base * 0.9, max: base * 1.1, avg: base });
        });
      }
    }
  }
  return out;
}

/** GET /api/sensors's answer. */
export function sensorsAnswer(size = 87, tick = 0) {
  return {
    readings: readings(size, tick),
    sources: [{ name: 'LibreHardwareMonitor', ok: true, readings: size }, { name: 'WireView Pro II', ok: true, readings: 6 }],
  };
}

/** Each piece of hardware's part (docs/develop/api/sensors.md, Parts): the WireView on the graphics card's cable is in the card's. */
const PARTS = /** @type {Record<string, { key: string, kind: string, source: string, name?: string }>} */ ({
  'AMD Ryzen 9 7950X': { key: 'cpu', kind: 'processor', source: 'LibreHardwareMonitor' },
  'NVIDIA GeForce RTX 4090': { key: 'gpu:pci-1-0-0', kind: 'graphics_card', source: 'NVML' },
  'ASUS ROG CROSSHAIR X670E HERO': { key: 'board', kind: 'board', source: 'Super I/O' },
  'Generic Memory': { key: 'memory', kind: 'memory', source: 'System' },
  'Samsung SSD 990 PRO 2TB': { key: 'src:lhm/ssd', kind: 'storage', source: 'LibreHardwareMonitor' },
  'WireView Pro II': { key: 'gpu:pci-1-0-0', kind: 'graphics_card', source: 'WireView', name: 'NVIDIA GeForce RTX 4090' },
});

/**
 * GET /api/sensors's answer with parts: `sensorsAnswer`'s readings, each with
 * its part, the graphics card also read by ASUS Power Detector+ (its connector's
 * power and six pins), and the parts with their key figures and the card's power
 * by its three sources. `tooFar`: cable and connector 40 W apart; `rates`: a
 * device's update rate in the card; `own`: source groups kept on their own.
 * @param {number} [size] @param {number} [tick]
 * @param {{ tooFar?: boolean, rates?: boolean, own?: string[] }} [opts]
 */
export function partsAnswer(size = 87, tick = 0, { tooFar = false, rates = false, own = [] } = {}) {
  /** @type {(Reading & { part: { key: string, name: string, kind: string, source: string, group: string } })[]} */
  const list = readings(size, tick).map((r) => {
    const base = r.hardware.replace(/ #\d+$/, '');
    const copy = r.id.split('/')[0];
    const p = PARTS[base];
    const group = `${p.source.toLowerCase().replace(/[^a-z]+/g, '_')}/${copy}${p.key === 'gpu:pci-1-0-0' ? '' : `-${base.toLowerCase().replace(/[^a-z0-9]+/g, '_')}`}`;
    const key = copy === '0' ? p.key : `${p.key}~${copy}`;
    const name = copy === '0' ? (p.name ?? base) : `${p.name ?? base} #${Number(copy) + 1}`;
    return { ...r, part: { key, name, kind: p.kind, source: p.source, group } };
  });
  const gpu = { key: 'gpu:pci-1-0-0', name: 'NVIDIA GeForce RTX 4090', kind: 'graphics_card' };
  const cable = list.find((r) => r.id === '0/wireview_pro_ii/power/12v_2x6');
  const board = list.find((r) => r.id === '0/nvidia_geforce_rtx_4090/power/gpu_package');
  const value = cable?.value ?? 350;
  const connector = Math.round((value - (tooFar ? 40 : 3)) * 10) / 10;
  if (cable) {
    const add = (/** @type {string} */ id, /** @type {string} */ label, /** @type {string} */ kind, /** @type {string} */ unit, /** @type {number} */ v) => list.push({
      id: `asus_power/pci-1-0-0/${id}`, label, hardware: 'ROG Strix RTX 4090', kind, unit, value: v, min: v * 0.9, max: v * 1.1, avg: v,
      part: { ...gpu, source: 'Power Detector+', group: 'asus_power/pci-1-0-0' },
    });
    add('power', 'Connector power', 'power', 'W', connector);
    for (let k = 1; k <= 6; k++) add(`pin${k}_current`, `Pin ${k} current`, 'current', 'A', 4.8 + k / 10);
  }
  if (rates) {
    list.push({ id: 'candela/virtual:gpu/update_rate', label: 'Update rate', hardware: 'ROG Strix RTX 4090', kind: 'other', unit: 'fps', value: 30, min: 30, max: 30, avg: 30,
      part: { ...gpu, source: 'Candela', group: 'candela/virtual:gpu' } });
  }
  // Source groups kept on their own: a part each.
  for (const r of list) {
    if (own.includes(r.part.group)) r.part = { key: `src:${r.part.group}`, name: r.hardware, kind: r.kind === 'power' ? 'power' : 'other', source: r.part.source, group: r.part.group };
  }
  /** @type {Map<string, any>} */
  const parts = new Map();
  for (const r of list) {
    let p = parts.get(r.part.key);
    if (!p) parts.set(r.part.key, (p = { key: r.part.key, name: r.part.name, kind: r.part.kind, readings: 0, sources: [], groups: [], figures: [] }));
    p.readings++;
    if (!p.sources.includes(r.part.source)) p.sources.push(r.part.source);
    if (!p.groups.some((/** @type {any} */ g) => g.key === r.part.group)) {
      const auto = own.includes(r.part.group) ? 'gpu:pci-1-0-0' : r.part.key;
      p.groups.push({ key: r.part.group, source: r.part.source, hardware: r.hardware, auto, chosen: own.includes(r.part.group) ? 'own' : null, part: r.part.key, movable: true });
    }
  }
  const fig = (/** @type {string} */ key, /** @type {string} */ role, /** @type {string} */ id) => {
    if (parts.has(key) && list.some((r) => r.id === id)) parts.get(key).figures.push({ role, id, history: `sensor:${id}` });
  };
  fig('cpu', 'temperature', '0/amd_ryzen_9_7950x/temperature/package');
  fig('cpu', 'load', '0/amd_ryzen_9_7950x/load/cpu_total');
  fig('cpu', 'power', '0/amd_ryzen_9_7950x/power/package');
  fig('gpu:pci-1-0-0', 'temperature', '0/nvidia_geforce_rtx_4090/temperature/gpu_core');
  fig('gpu:pci-1-0-0', 'load', '0/nvidia_geforce_rtx_4090/load/gpu_core');
  fig('memory', 'load', '0/generic_memory/load/memory');
  fig('memory', 'used', '0/generic_memory/data/memory_used');
  const card = parts.get('gpu:pci-1-0-0');
  if (card && cable && board && !own.includes(cable.part.group)) {
    const pct = (/** @type {number} */ v) => Math.round(((v - value) / value) * 10000) / 100;
    const margin = Math.round((value - connector) * 100) / 100;
    card.figures.push({ role: 'power', id: cable.id, history: 'wireview.power' });
    card.power = {
      headline: cable.id, value, margin_w: margin, too_far: tooFar,
      sources: [
        { id: cable.id, source: 'WireView', measures: 'cable', value, same: true, too_far: false },
        { id: 'asus_power/pci-1-0-0/power', source: 'Power Detector+', measures: 'connector', value: connector, same: true, too_far: tooFar,
          delta_w: Math.round((connector - value) * 100) / 100, delta_pct: pct(connector), allowed_w: Math.max(10, value * 0.05) },
        { id: board.id, source: 'NVML', measures: 'board', value: board.value, same: false, too_far: false,
          delta_w: Math.round((board.value - value) * 100) / 100, delta_pct: pct(board.value) },
      ],
    };
  }
  return {
    readings: list,
    sources: [{ name: 'LibreHardwareMonitor', ok: true, readings: size }, { name: 'WireView Pro II', ok: true, readings: 6 }, { name: 'ASUS Power Detector+', ok: true, readings: 7 }],
    parts: [...parts.values()],
    update_rates: rates,
  };
}
