// @ts-check
// The PC the demo shows: made up, and nobody's. Every reading of it is a function
// of the time, so the live values, the smallest and largest of the last minutes and
// the graphs of the last hours all come from the same numbers and agree.
//
// The processor, the motherboard, the memory, the drives and the network are the
// demo's own (`HARDWARE`): while recording, the service reads them from a pretend
// LibreHardwareMonitor (tools/lhm.js), so it sorts and names them as it would a real
// PC's. The graphics cards and the power meter are the service's own demo cards
// (crates/candela-daemon/src/monitor/demo.rs); `cards` gives their readings.
//
// The PC's day is told backwards from the moment the page was opened: it is played on
// now, and was yesterday at the same hour (`doing`).

/**
 * The moment the recorded values are taken at, in seconds since 1970: any moment
 * will do, it only has to stay the same for the recorded files to.
 */
export const RECORDED_AT = 1_800_000_000;

/** `v` in steps of `step`, without the noise of binary fractions. @param {number} v @param {number} step */
export const round = (v, step) => Number((Math.round(v / step) * step).toPrecision(10));

/** @param {number} v @param {number} lo @param {number} hi */
const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));

/**
 * A slow, even wander between about -1 and 1, another for every `seed`.
 * @param {number} t  Seconds. @param {number} seed @param {number} [pace]  Seconds a swing takes, about.
 */
export const wander = (t, seed, pace = 20) => {
  const w = (2 * Math.PI * t) / pace;
  return 0.5 * Math.sin(w * (1 + 0.07 * (seed % 5)) + seed * 1.7) + 0.3 * Math.sin(w * 2.3 + seed * 4.1) + 0.2 * Math.sin(w * 5.7 + seed * 2.9);
};

/**
 * What the PC does at a moment.
 * @typedef {object} Now
 * @property {number} t  Seconds since 1970.
 * @property {number} game  The graphics card's load in %, as a game comes and goes.
 * @property {number} cpu  The processor's load in %.
 * @property {number} heat  The processor's temperature in °C.
 * @property {number} coolant  The coolant's, slower than the processor's.
 */

/** One day, in hours before the page was opened: when a game ran and when the PC slept; else it was only on. */
export const DAY = /** @type {const} */ ([
  { from: 0.85, to: 0, what: 'game' },
  { from: 4.1, to: 2.2, what: 'game' },
  { from: 17, to: 9.2, what: 'asleep' },
]);

/** What the PC was doing at `t`, on a page opened at `opened`. @param {number} t @param {number} opened @returns {'game' | 'on' | 'asleep'} */
export function doing(t, opened) {
  const ago = t >= opened ? 0 : ((opened - t) / 3600) % 24;
  return DAY.find((d) => ago <= d.from && ago >= d.to)?.what ?? 'on';
}

/** The graphics card's load in %: menus and matches while a game runs, next to nothing otherwise. @param {number} t @param {number} opened */
function cardLoad(t, opened) {
  const match = clamp((0.5 + 0.5 * wander(t, 1, 420) - 0.3) / 0.22, 0, 1);
  const game = 27 + 66 * match * match * (3 - 2 * match) + 3 * wander(t, 2, 5);
  return clamp(doing(t, opened) === 'game' ? game : 4 + 4 * wander(t, 2, 40), 0, 99);
}

/** What the PC does `t` seconds after 1970. @param {number} t @param {number} [opened]  When the page was opened. @returns {Now} */
export function at(t, opened = RECORDED_AT) {
  const game = cardLoad(t, opened);
  const cpu = clamp(9 + game * 0.38 + 7 * wander(t, 3, 13) + 3 * wander(t, 9, 4), 1, 100);
  // Water and metal follow the load late: the wave of a third of a minute and a minute ago.
  const late = cardLoad(t - 20, opened), later = cardLoad(t - 60, opened);
  return {
    t,
    game,
    cpu,
    heat: 43 + late * 0.27 + cpu * 0.09 + wander(t, 5, 7),
    coolant: 29.5 + later * 0.065 + 0.2 * wander(t, 11, 90),
  };
}

/**
 * A sensor of the made-up PC, as LibreHardwareMonitor would list it.
 * @typedef {object} Sensor
 * @property {string} id  LibreHardwareMonitor's (`/amdcpu/0/load/0`).
 * @property {string} type  Its kind there (`Load`).
 * @property {string} name
 * @property {(now: Now) => number} value
 */

const CORES = [1, 2, 3, 4, 5, 6, 7, 8];

/** @param {string} id @param {string} type @param {string} name @param {(now: Now) => number} value @returns {Sensor} */
const s = (id, type, name, value) => ({ id, type, name, value });

/**
 * A drive with its temperature, how full it is and what it moves.
 * @param {string} name @param {number} n @param {number} full  % @param {number} warm  °C at rest
 */
const drive = (name, n, full, warm) => ({
  name,
  sensors: [
    s(`/nvme/${n}/temperature/0`, 'Temperature', 'Composite Temperature', (p) => round(warm + p.game * 0.05 + 0.6 * wander(p.t, 20 + n, 60), 1)),
    s(`/nvme/${n}/load/30`, 'Load', 'Used Space', () => full),
    s(`/nvme/${n}/load/33`, 'Load', 'Total Activity', (p) => round(Math.max(0, 3 + 12 * wander(p.t, 30 + n, 9)), 0.1)),
    s(`/nvme/${n}/throughput/54`, 'Throughput', 'Read Rate', (p) => round(Math.max(0, 40 + 160 * wander(p.t, 40 + n, 11)), 0.1)),
    s(`/nvme/${n}/throughput/55`, 'Throughput', 'Write Rate', (p) => round(Math.max(0, 12 + 45 * wander(p.t, 50 + n, 8)), 0.1)),
  ],
});

/** The made-up PC's hardware. @type {{ name: string, chip?: string, sensors: Sensor[] }[]} */
export const HARDWARE = [
  {
    name: 'ASUS ROG CROSSHAIR X870E EXTREME',
    chip: 'Nuvoton NCT6701D',
    sensors: [
      s('/lpc/nct6701d/0/voltage/0', 'Voltage', 'Vcore', (p) => round(1.12 + p.cpu * 0.0014 + 0.01 * wander(p.t, 60, 5), 0.001)),
      s('/lpc/nct6701d/0/voltage/1', 'Voltage', '+5V', (p) => round(5.04 + 0.01 * wander(p.t, 61, 40), 0.01)),
      s('/lpc/nct6701d/0/voltage/4', 'Voltage', '+12V', (p) => round(12.09 - p.game * 0.0006 + 0.01 * wander(p.t, 62, 30), 0.01)),
      s('/lpc/nct6701d/0/temperature/2', 'Temperature', 'Motherboard', (p) => round(34 + p.game * 0.03, 1)),
      s('/lpc/nct6701d/0/temperature/3', 'Temperature', 'VRM', (p) => round(41 + p.cpu * 0.16, 1)),
      s('/lpc/nct6701d/0/temperature/4', 'Temperature', 'Chipset', (p) => round(48 + p.game * 0.06, 1)),
      s('/lpc/nct6701d/0/fan/0', 'Fan', 'Chassis Fan #1', (p) => round(720 + p.heat * 5 + 6 * wander(p.t, 63, 6), 1)),
      s('/lpc/nct6701d/0/control/0', 'Control', 'Chassis Fan #1', (p) => round(26 + p.heat * 0.25, 1)),
    ],
  },
  {
    name: 'AMD Ryzen 7 9700X',
    sensors: [
      s('/amdcpu/0/load/0', 'Load', 'CPU Total', (p) => round(p.cpu, 0.1)),
      ...CORES.map((n) => s(`/amdcpu/0/load/${n}`, 'Load', `CPU Core #${n}`, (p) => round(clamp(p.cpu * (1.25 - n * 0.055) + 9 * wander(p.t, 70 + n, 5), 0, 100), 0.1))),
      s('/amdcpu/0/temperature/2', 'Temperature', 'Core (Tctl/Tdie)', (p) => round(p.heat, 0.1)),
      s('/amdcpu/0/temperature/3', 'Temperature', 'CCD1 (Tdie)', (p) => round(p.heat - 2.4 + 0.4 * wander(p.t, 80, 4), 0.1)),
      s('/amdcpu/0/power/0', 'Power', 'Package', (p) => round(27 + p.cpu * 1.05 + 1.5 * wander(p.t, 81, 4), 0.1)),
      s('/amdcpu/0/voltage/2', 'Voltage', 'Core (SVI3 TFN)', (p) => round(1.1 + p.cpu * 0.0013, 0.001)),
      ...CORES.map((n) => s(`/amdcpu/0/clock/${n}`, 'Clock', `Core #${n}`, (p) => round(4350 + clamp(p.cpu * 13, 0, 1000) + 130 * wander(p.t, 90 + n, 6), 25))),
    ],
  },
  {
    name: 'Total Memory',
    sensors: [
      s('/ram/load/0', 'Load', 'Memory', (p) => round(used(p) / 0.64, 0.1)),
      s('/ram/data/0', 'Data', 'Memory Used', (p) => round(used(p), 0.1)),
      s('/ram/data/1', 'Data', 'Memory Available', (p) => round(64 - used(p), 0.1)),
    ],
  },
  drive('Samsung SSD 990 PRO 2TB', 0, 58.4, 41),
  drive('WD_BLACK SN850X 4000GB', 1, 36.9, 38),
  {
    name: 'Ethernet',
    sensors: [
      s('/nic/ethernet/throughput/7', 'Throughput', 'Upload Speed', (p) => round(Math.max(0.01, 0.2 + 0.25 * wander(p.t, 100, 6)), 0.01)),
      s('/nic/ethernet/throughput/8', 'Throughput', 'Download Speed', (p) => round(Math.max(0.02, 1.4 + 2.2 * wander(p.t, 101, 9)), 0.01)),
    ],
  },
];

/** Memory in use, in GB of 64. @param {Now} p */
const used = (p) => 21.5 + p.game * 0.07 + 0.4 * wander(p.t, 12, 80);

/** Each pin's share of a current (monitor/demo.rs, `pin_share`). @param {number} n */
const share = (n) => 1 + Math.abs(n - 3.5) * -0.02 + 0.025;
const PINS = [1, 2, 3, 4, 5, 6];

/** The first card's power limit, in W: what `GET /api/gpu` has as its default and the sensor reads untouched. */
export const POWER_LIMIT = 575;

/** A demo card's readings as its driver names them; gives what its cable carries, in W. @param {string} card @param {number} t @param {number} pct  Its load. @param {Record<string, number>} out */
function driver(card, t, pct, out) {
  const fan = round(30 + pct * 0.35, 1), wobble = wander(t, 13, 6);
  const board = 38 + pct * 4.6 + wobble * 3;
  const id = `nvml/${card}`;
  out[`${id}/temp`] = round(38 + pct * 0.34 + wobble * 0.6, 1);
  out[`${id}/load`] = round(pct, 1);
  out[`${id}/power`] = round(board, 0.1);
  out[`${id}/power_limit`] = POWER_LIMIT;
  out[`${id}/clock_graphics`] = round(2010 + pct * 5.2, 15);
  out[`${id}/clock_memory`] = 14001;
  out[`${id}/fan1`] = fan;
  out[`${id}/fan2`] = fan;
  out[`${id}/fan1_rpm`] = round(fan * 36, 10);
  out[`${id}/fan2_rpm`] = round(fan * 40, 10);
  out[`${id}/vram_used`] = round(2.1 + pct * 0.12, 0.01);
  return board * 0.955;
}

/** The connector's pins at `watts`, by `name(pin, what)`; gives the busiest pin's current. @param {number} watts @param {number} volts @param {(n: number, what: string) => string} name @param {Record<string, number>} out */
function pins(watts, volts, name, out) {
  let max = 0;
  for (const n of PINS) {
    const a = round((watts / volts / PINS.length) * share(n), 0.01);
    max = Math.max(max, a);
    out[name(n, 'current')] = a;
    out[name(n, 'voltage')] = volts;
    out[name(n, 'power')] = round(a * volts, 0.1);
  }
  return max;
}

/** The demo cards' and the power meter's readings, by id. @param {Now} now @param {Record<string, number>} out */
function cards({ t, game }, out) {
  const cable = driver('pci-1-0-0', t, game, out);
  const watts = cable - 2 - cable * 0.004;
  const amps = watts / 12.04;
  const p = 'asus_power/pci-1-0-0';
  const max = pins(watts, 12.04, (n, what) => `${p}/pin${n}_${what}`, out);
  out[`${p}/power`] = round(watts, 0.1);
  out[`${p}/current`] = round(amps, 0.1);
  out[`${p}/current_max`] = max;
  out[`${p}/imbalance`] = round((max / (amps / PINS.length) - 1) * 100, 0.1);
  out[`${p}/input_voltage`] = 12.04;
  const w = 'wireview/DEMO0WV2';
  pins(cable, 12.08, (n, what) => `${w}/pin${n}_${what}`, out);
  out[`${w}/power`] = round(cable, 0.1);
  out[`${w}/current`] = round(cable / 12.08, 0.01);
  out[`${w}/voltage`] = 12.08;
  out[`${w}/temp_in`] = round(29 + game * 0.08, 0.1);
  out[`${w}/temp_out`] = round(30 + game * 0.1, 0.1);
}

/** The coolant's temperature, which the cooler reports, not a sensor of `HARDWARE`. @param {number} t @param {number} [opened] */
export const coolantAt = (t, opened = RECORDED_AT) => round(at(t, opened).coolant, 0.1);

/**
 * Every reading of the made-up PC at a moment, by the service's id for it.
 * @param {number} t  Seconds since 1970. @param {number} [opened]  When the page was opened.
 */
export function readingsAt(t, opened = RECORDED_AT) {
  const now = at(t, opened);
  /** @type {Record<string, number>} */
  const out = {};
  cards(now, out);
  // A network adapter's speeds in Mbit/s, as the service gives them (crates/candela-sensors/src/lhm.rs).
  for (const hw of HARDWARE) for (const x of hw.sensors) out[`lhm${x.id}`] = x.id.startsWith('/nic/') ? round(x.value(now) * 8.388608, 0.01) : x.value(now);
  return out;
}
