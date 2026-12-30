// Graphics cards as `GET /api/gpu` sends them, for the GPU page's tests: each
// with the temperatures its driver reports and its memory as the service counts
// it (`memory`, crates/candela-gpu memory.rs).

const control = (/** @type {object} */ over) => ({ supported: true, writable: true, step: 1, changed: false, ...over });

/**
 * A GPU of `GET /api/gpu`.
 * @param {string} id @param {string} name @param {'nvidia' | 'amd'} vendor @param {object} live @param {object} [more]
 */
export function gpu(id, name, vendor, live, more = {}) {
  return {
    id, name, vendor, backend: vendor === 'nvidia' ? 'nvml' : 'adlx', driver_version: '1.0', experimental: false,
    live: { core_clock_mhz: 2400, power_w: 300, temp_c: 60, fans: [], ...live },
    power_limit: control({ field: 'power_limit_w', unit: 'W', current: 360, default: 360, min: 200, max: 400 }),
    core_offset: control({ field: 'core_offset_mhz', unit: 'MHz', current: 0, default: 0, min: -500, max: 500 }),
    mem_offset: control({ field: 'mem_offset_mhz', unit: 'MHz', current: 0, default: 0, min: -500, max: 1500 }),
    notes: [],
    ...more,
  };
}

/**
 * `memory` as the service sends it.
 * @param {object} m
 */
export function memory(m) {
  return { bus_width_from: 'driver', vram_mb: null, type: null, chip: null, chips: null, chip_gb: null, clamshell: null, front_from: 'table', ...m };
}

/** ASUS Power Detector+ reading normally, with all four board spots, as in GPU Tweak III. */
export const PD = {
  state: 'ok', card: 'ROG Astral RTX 5090 OC', confirmed: true, total_w: 583, watts: 576, amps: 49.2, input_v: 11.9,
  levels: { low_a: 0.01, warn_a: 9.2, alert_a: 12.5, critical_a: 17 }, rating_a: 9.5,
  pins: [1, 2, 3, 4, 5, 6].map((pin) => ({ pin, amps: 8 + pin / 10, max_amps: 8.6, volts: 11.9, watts: 96, level: 'normal' })),
  thermal_map: { top: 40.2, left: 39.4, right: 40, bottom: 41, centre: 38, fan_rpm: 1240 },
};

/** Power Detector+'s eight words as the service names them: by their side of GPU Tweak III's map. */
const WORDS = [
  ['Left VRM', 'vrm', 'left'], ['Top', 'board', 'top'], ['Right VRM', 'vrm', 'right'], ['Top', 'board', 'top'],
  ['Bottom', 'board', 'bottom'], ['Right VRM', 'vrm', 'right'], ['Not on GPU Tweak III\'s map', 'board', null], ['Left VRM', 'vrm', 'left'],
];
/** The owner's HWMonitor values on an idle Astral RTX 5090, w0 to w7. */
export const IDLE = [40.5, 43.1, 42.3, 43.1, 44.1, 42.8, 36.3, 41.6];

/** The ROG Astral RTX 5090's eight sensor chips, as the service sends them (crates/candela-smbus asus_power.rs): the last number is the one word shown at the chip. */
export const ASTRAL_LAYOUT = {
  id: 'astral-5090',
  name: 'ROG Astral RTX 5090 (board CG14530BS)',
  spots: [
    ['SU317', 0.11, 0.16, 'top of the left VRM column, by the bracket', [0, 7], 7],
    ['SU310', 0.09, 0.91, 'bottom of the left VRM column', [0, 7], 0],
    ['SU316', 0.33, 0.17, 'above the top-left memory chips, by a memory phase', [1, 3], 3],
    ['SU315', 0.93, 0.16, 'beside the 12V-2x6 connector', [1, 3], 1],
    ['SU314', 0.7, 0.12, 'top of the right VRM column', [2, 5], 5],
    ['SU313', 0.71, 0.94, 'bottom of the right VRM column', [2, 5], 2],
    ['SU311', 0.23, 0.98, 'bottom edge, above the left of the PCI Express fingers', [4, 6], 6],
    ['SU312', 0.49, 0.86, 'below the bottom-right memory chip', [4, 6], 4],
  ].map(([name, x, y, place, words, word]) => ({ name, x, y, place, words, word: /** @type {number} */ (word) })),
};

/** The layout with the owner's placing applied, as the service sends it: a word placed changes places with the one shown there. @param {Record<string, string>} placed */
function layoutWith(placed) {
  const spots = ASTRAL_LAYOUT.spots.map((s) => ({ ...s }));
  for (const [key, name] of Object.entries(placed)) {
    const word = Number(key.slice(1));
    const [from, to] = [spots.find((s) => s.word === word), spots.find((s) => s.name === name)];
    if (from && to) [from.word, to.word] = [to.word, word];
  }
  return { ...ASTRAL_LAYOUT, spots };
}

/**
 * Power Detector+'s board words at these values (w0 to w7), on the Astral RTX 5090's board, with the owner's placing.
 * @param {number[]} [c] @param {Record<string, string>} [placed]
 */
export function boardWords(c = IDLE, placed = {}) {
  return {
    confirmed: false, model: '1043:89E3', layout: layoutWith(placed), placed,
    words: WORDS.map(([name, part, side], word) => ({ word, id: `w${word}`, name, part, side, c: c[word], raw: ` 0x${Math.round(c[word] * 10).toString(16).padStart(4, '0')}`.trim() })),
  };
}

/** Power Detector+ from a service that sends all eight board words; the sides are GPU Tweak III's means of them. */
export const PD_WORDS = {
  ...PD,
  thermal_map: { top: 43.1, left: 41.05, right: 42.55, bottom: 44.1, centre: 40.2, fan_rpm: 0 },
  board: boardWords(),
};

/** NVML's PCIe counters as HWMonitor showed them on the Astral: nine link recoveries, no errors. */
export const PCIE_CLEAN = ['replay', 'replay_rollover', 'recovery', 'correctable', 'non_fatal', 'fatal', 'receiver', 'lcrc', 'lane', 'unsupported_req', 'bad_tlp', 'bad_dllp', 'nak_received', 'nak_sent']
  .map((id) => ({ id, count: id === 'recovery' ? 9 : 0 }));

const GB202 = memory({ bus_width_bits: 512, vram_mb: 32607, type: 'GDDR7', chip: 'GB202', chips: 16, chip_gb: 2, per_side: 16, clamshell: false, front: { top: 4, left: 5, right: 5, bottom: 2 } });

/** The cards the map is checked on, by id. */
export const CARDS = {
  // RTX 3090 (Windows, NVAPI's hot spot and memory junction): 24 chips, 12 on each side.
  rtx3090: gpu('rtx3090', 'NVIDIA GeForce RTX 3090', 'nvidia', { temp_c: 62, hotspot_c: 74, vram_temp_c: 78, mem_clock_mhz: 9751 }, {
    memory: memory({ bus_width_bits: 384, vram_mb: 24576, type: 'GDDR6X', chip: 'GA102', chips: 24, chip_gb: 1, per_side: 12, clamshell: true, front: { top: 3, left: 4, right: 4, bottom: 1 } }),
  }),
  // RTX 4090: 12 chips on the front; NVAPI's memory slot isn't known on RTX 40, so no memory value.
  rtx4090: gpu('rtx4090', 'NVIDIA GeForce RTX 4090', 'nvidia', { temp_c: 58, hotspot_c: 69, vram_temp_c: null, mem_clock_mhz: 10501 }, {
    memory: memory({ bus_width_bits: 384, vram_mb: 24564, type: 'GDDR6X', chip: 'AD102', chips: 12, chip_gb: 2, per_side: 12, clamshell: false, front: { top: 3, left: 4, right: 4, bottom: 1 } }),
  }),
  // RTX 5090 (Linux, NVML only): the GPU's temperature and its 16 chips.
  rtx5090: gpu('rtx5090', 'NVIDIA GeForce RTX 5090', 'nvidia', { temp_c: 55, hotspot_c: null, vram_temp_c: null, mem_clock_mhz: 14001 }, { memory: GB202 }),
  // ROG Astral RTX 5090 from an older service: Power Detector+'s four spots, as GPU Tweak III shows them.
  astral: gpu('astral', 'NVIDIA GeForce RTX 5090', 'nvidia', { temp_c: 38, hotspot_c: null, vram_temp_c: null, mem_clock_mhz: 14001, fans: [{ percent: 30, rpm: 1100 }, { percent: 30, rpm: 1240 }] }, {
    power_detector: PD, memory: GB202,
  }),
  // ROG Astral RTX 5090 with everything: the eight board words by name, NVML's clocks, PCIe counters and fans.
  astral8: gpu('astral8', 'NVIDIA GeForce RTX 5090', 'nvidia', {
    temp_c: 40.2, hotspot_c: null, vram_temp_c: null, core_clock_mhz: 1050, mem_clock_mhz: 14001, sm_clock_mhz: 1050, video_clock_mhz: 1455, power_w: 67.39,
    load_pct: 6, mem_load_pct: 13, vram_used_mb: 650, vram_total_mb: 32607, fans: [{ percent: 0, rpm: 0 }, { percent: 0, rpm: 0 }],
    pcie: { generation: 5, width: 16, max_generation: 5, max_width: 16 }, pcie_errors: PCIE_CLEAN,
  }, { power_detector: PD_WORDS, memory: GB202, power_limit: control({ field: 'power_limit_w', unit: 'W', current: 600, default: 600, min: 400, max: 600 }) }),
  // RX 7900 XTX with what ADL's PMLog gives; ADLX's 24 GB of GDDR6 on Navi 31's 384 bits.
  xtx: gpu('xtx', 'AMD Radeon RX 7900 XTX', 'amd', { temp_c: 63, hotspot_c: 86, vram_temp_c: 74, mcd_hotspot_c: 71, vr_core_c: 68, vr_soc_c: null, vr_mem_c: 64, mem_clock_mhz: 2500, fan_rpm: 1712 }, {
    memory: memory({ bus_width_bits: 384, bus_width_from: 'table', vram_mb: 24560, type: 'GDDR6', chip: 'Navi 31', chips: 12, chip_gb: 2, per_side: 12, clamshell: false, front: { top: 4, left: 0, right: 4, bottom: 4 } }),
  }),
  // A GPU Candela's table doesn't know: six positions from NVML's 192 bits, spread around the die.
  unknown: gpu('unknown', 'NVIDIA Example GPU', 'nvidia', { temp_c: 50, hotspot_c: 61, vram_temp_c: null }, {
    memory: memory({ bus_width_bits: 192, vram_mb: 12282, chips: 6, chip_gb: 2, per_side: 6, clamshell: false, front: { top: 1, left: 2, right: 2, bottom: 1 }, front_from: 'count' }),
  }),
};
