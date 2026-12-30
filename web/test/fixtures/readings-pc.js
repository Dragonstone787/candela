// @ts-check
// `GET /api/signals` of a made-up PC with everything a reading chooser meets: two
// graphics cards of one model (the first with ASUS Power Detector+), a WireView,
// 32 threads, HWiNFO beside Candela's own sources, a motherboard with unnamed
// sensors and fans that stand, a cooler, a power supply, drives and devices that
// only have an update rate. Names, labels and ids are the service's.

/** @type {any[]} */
const sensors = [];
/** @type {Record<string, number>} */
const signals = {};
/** @param {string} hardware @param {string} part @param {string} part_key */
const on = (hardware, part, part_key) => (/** @type {string} */ id, /** @type {string} */ label, /** @type {string} */ kind, /** @type {number} */ value, /** @type {string} */ unit) => {
  sensors.push({ name: `sensor:${id}`, hardware, part, part_key, label, kind, unit, min: value, max: value });
  signals[`sensor:${id}`] = value;
};

const CPU = 'AMD Ryzen 9 9950X3D';
const cpu = on(CPU, CPU, 'cpu');
cpu('system/cpu/load', 'CPU total', 'load', 18, '%');
cpu('system/cpu/clock', 'Average core clock', 'clock', 5210, 'MHz');
for (let i = 0; i < 32; i++) {
  cpu(`system/cpu/${i}/load`, `CPU #${i}`, 'load', 10 + i, '%');
  cpu(`system/cpu/${i}/clock`, `CPU #${i}`, 'clock', 5000 + i, 'MHz');
}
cpu('pawnio/cpu/tctl', 'Tctl', 'temperature', 61.5, '°C');
cpu('pawnio/cpu/tccd1', 'Tccd1', 'temperature', 58, '°C');
cpu('pawnio/cpu/tccd2', 'Tccd2', 'temperature', 52, '°C');
cpu('hwinfo/f0000001/0/100', 'CPU (Tctl/Tdie)', 'temperature', 61.6, '°C');
cpu('hwinfo/f0000001/0/200', 'CPU Package Power', 'power', 92, 'W');

const card = (/** @type {number} */ bus, /** @type {string} */ part, /** @type {number} */ off) => {
  const g = on('NVIDIA GeForce RTX 5090', part, `gpu:pci-${bus}-0-0`);
  const id = (/** @type {string} */ x) => `nvml/pci-${bus}-0-0/${x}`;
  g(id('temp'), 'GPU core', 'temperature', 63 - off, '°C');
  g(id('vram_temp'), 'GPU memory junction', 'temperature', 78 - off, '°C');
  g(id('fan1'), 'Fan 1 speed', 'load', 52 - off, '%');
  g(id('fan2'), 'Fan 2 speed', 'load', 52 - off, '%');
  g(id('load'), 'GPU core', 'load', 97 - off, '%');
  g(id('vram_load'), 'VRAM', 'load', 44 - off, '%');
  g(id('power'), 'Board power', 'power', 498 - off, 'W');
  g(id('power_limit'), 'Power limit', 'power', 600, 'W');
  g(id('fan1_rpm'), 'Fan 1', 'fan', 1870 - off, 'RPM');
  g(id('fan2_rpm'), 'Fan 2', 'fan', 2080 - off, 'RPM');
  g(id('clock_graphics'), 'Core', 'clock', 2805 - off, 'MHz');
  g(id('clock_memory'), 'Memory', 'clock', 14001, 'MHz');
  g(id('voltage'), 'GPU core', 'voltage', 0.985, 'V');
  g(id('vram_used'), 'VRAM used', 'data', 14.2, 'GB');
  g(id('pcie_replays'), 'PCIe replays', 'other', 0, '');
};
// The second card first, as a list sorted by other things may have it.
card(2, 'NVIDIA GeForce RTX 5090 · PCIEX16_2', 30);
card(1, 'ROG Astral RTX 5090 OC · PCIEX16_1', 0);
const pd = on('ROG Astral RTX 5090 OC', 'ROG Astral RTX 5090 OC · PCIEX16_1', 'gpu:pci-1-0-0');
for (let n = 1; n <= 6; n++) {
  pd(`asus_power/pci-1-0-0/pin${n}_current`, `Pin ${n} current`, 'current', 6.6 + n / 10, 'A');
  pd(`asus_power/pci-1-0-0/pin${n}_voltage`, `Pin ${n} voltage`, 'voltage', 12.04, 'V');
  pd(`asus_power/pci-1-0-0/pin${n}_power`, `Pin ${n} power`, 'power', 80, 'W');
}
pd('asus_power/pci-1-0-0/power', 'Connector power', 'power', 482, 'W');
pd('asus_power/pci-1-0-0/current', 'Connector current', 'current', 40.1, 'A');
pd('asus_power/pci-1-0-0/current_max', 'Highest pin current', 'current', 7.2, 'A');
pd('asus_power/pci-1-0-0/pins_idle', 'Pins without current', 'other', 0, '');
pd('asus_power/pci-1-0-0/input_voltage', 'Input voltage', 'voltage', 12.04, 'V');
pd('asus_power/pci-1-0-0/board_w3', 'Board: VRM (word 3)', 'temperature', 66, '°C');

const wv = on('WireView Pro II', 'WireView Pro II', 'src:wireview/DEMO0WV2');
for (let n = 1; n <= 6; n++) {
  wv(`wireview/DEMO0WV2/pin${n}_voltage`, `12V pin ${n} voltage`, 'voltage', 12.08, 'V');
  wv(`wireview/DEMO0WV2/pin${n}_current`, `12V pin ${n} current`, 'current', 6.7 + n / 10, 'A');
  wv(`wireview/DEMO0WV2/pin${n}_power`, `12V pin ${n} power`, 'power', 82, 'W');
}
wv('wireview/DEMO0WV2/power', 'Total power', 'power', 486, 'W');
wv('wireview/DEMO0WV2/current', 'Total current', 'current', 40.3, 'A');
wv('wireview/DEMO0WV2/voltage', 'Average voltage', 'voltage', 12.08, 'V');
wv('wireview/DEMO0WV2/temp_in', 'Onboard temperature (in)', 'temperature', 36.5, '°C');
wv('wireview/DEMO0WV2/temp_out', 'Onboard temperature (out)', 'temperature', 38.5, '°C');
wv('wireview/DEMO0WV2/vdd', 'Supply voltage (Vdd)', 'voltage', 3.31, 'V');
wv('wireview/DEMO0WV2/psu_cap', 'PSU capability (sense pins)', 'power', 600, 'W');
wv('wireview/DEMO0WV2/fault_status', 'Active faults (bit mask)', 'other', 0, '');

const board = on('Nuvoton NCT6799D', 'ROG STRIX X870E-E GAMING WIFI', 'board');
board('superio/0290/systin', 'SYSTIN', 'temperature', 34, '°C');
board('superio/0290/cputin', 'CPUTIN', 'temperature', 41, '°C');
for (let n = 0; n < 5; n++) board(`superio/0290/auxtin${n}`, `AUXTIN${n}`, 'temperature', 20 + n, '°C');
board('superio/0290/pch_die', 'Chipset die', 'temperature', 52, '°C');
for (let n = 1; n <= 7; n++) board(`superio/0290/fan${n}`, n === 1 ? 'CPU fan' : `Chassis fan ${n}`, 'fan', n < 4 ? 900 + n : 0, 'RPM');
for (let n = 0; n < 12; n++) board(`superio/0290/in${n}`, n ? `Voltage ${n}` : 'Vcore', 'voltage', 1.1, 'V');

const aio = on('Galahad II LCD', 'Galahad II LCD', 'dev:lianli_aio:1');
aio('lianli_aio:1/coolant', 'Coolant', 'temperature', 31.5, '°C');
aio('candela/lianli_aio:1/update_rate', 'Update rate', 'other', 30, 'Hz');
const psu = on('Corsair HX1500i', 'Corsair HX1500i', 'dev:corsair_psu:1');
psu('corsair_psu:1/output_power', 'Output power', 'power', 702, 'W');
psu('corsair_psu:1/temperature1', 'Temperature (voltage regulators)', 'temperature', 44, '°C');
psu('corsair_psu:1/fan', 'Fan', 'fan', 0, 'RPM');
psu('corsair_psu:1/12v_current', '12 V rail current', 'current', 55, 'A');
psu('corsair_psu:1/12v_voltage', '12 V rail voltage', 'voltage', 12.1, 'V');

const mem = on('System memory', 'Memory', 'memory');
mem('system/mem/used', 'Physical memory used', 'data', 21, 'GB');
mem('system/mem/load', 'Physical memory load', 'load', 33, '%');
for (const n of [1, 2]) on(`DDR5 DIMM ${n}`, 'Memory', 'memory')(`hwmon/spd5118-${n}/temp1`, 'Temperature 1', 'temperature', 40 + n, '°C');
for (const [n, model] of [[0, 'Samsung SSD 990 PRO 4TB'], [1, 'WD_BLACK SN850X 2TB']]) {
  const d = on(String(model), String(model), `src:hwmon/nvme-pci-0${n}00`);
  d(`hwmon/nvme-pci-0${n}00/temp1`, 'Composite', 'temperature', 47, '°C');
  d(`hwmon/nvme-pci-0${n}00/temp2`, 'Sensor 1', 'temperature', 47, '°C');
}
const volumes = on('Volumes', 'Volumes', 'volumes');
for (const [n, used] of [['C', 67], ['D', 43]]) {
  volumes(`volume/${String(n).toLowerCase()}/used`, `${n}: used`, 'load', Number(used), '%');
  volumes(`volume/${String(n).toLowerCase()}/free`, `${n}: free`, 'data', 620, 'GB');
}
for (const [what, label] of [['down', 'Download'], ['up', 'Upload']]) on('Intel I226-V', 'Intel I226-V', 'net:i226')(`net/i226/${what}`, String(label), 'throughput', 12, 'Mbit/s');
on('Calculated', 'Calculated', 'calculated')('calc/delta', 'Loop delta-T', 'temperature', 6.2, '°C');
for (const [id, name] of [['q6', 'Keychron Q6 HE 8K'], ['mouse', 'A mouse with a very long name that fits nowhere']]) {
  on(name, name, `dev:${id}`)(`candela/${id}/update_rate`, 'Update rate', 'other', 60, 'Hz');
}

/** The common values: name, description, unit, value (none: listed only). @type {[string, string, string, number?][]} */
const COMMON = [
  ['cpu.temp', 'CPU temperature (Tctl/Tdie or package)', '°C', 61.5], ['cpu.load', 'CPU load, all cores', '%', 18],
  ['cpu.power', 'CPU package power', 'W', 92], ['cpu.clock', 'Average CPU core clock', 'MHz', 5210],
  ['gpu.temp', 'GPU temperature', '°C', 63], ['gpu.hotspot', 'GPU hot spot temperature', '°C'],
  ['gpu.vram_temp', 'GPU memory (VRAM) temperature', '°C', 78], ['gpu.load', 'GPU load', '%', 97],
  ['gpu.power', 'GPU power draw', 'W', 498], ['gpu.power_load', 'GPU power draw in percent of its power limit', '%', 83],
  ['gpu.clock', 'GPU core clock', 'MHz', 2805], ['gpu.vram_load', 'GPU memory (VRAM) in use', '%', 44], ['gpu.fan', 'GPU fan speed', '%', 52],
  ['mem.load', 'System memory in use', '%', 33],
  ['wireview.power', 'WireView: power through the 12V-2x6 cable', 'W', 486], ['wireview.current', 'WireView: total 12V current', 'A', 40.3],
  ['wireview.current_max', 'WireView: highest current on any 12V pin (pins are rated 9.5 A)', 'A', 7.3],
  ['wireview.imbalance', 'WireView: how far the busiest pin is above the average pin current', '%', 4],
  ['wireview.voltage', 'WireView: average 12V pin voltage', 'V', 12.08], ['wireview.temp', 'WireView: hottest temperature sensor', '°C', 38.5],
  ['wireview.fault', 'WireView: 1 while the device reports a fault, else 0', '', 0],
  ['gpu.pin_current_max', 'ASUS Power Detector+: highest current on any 12V pin of the graphics card (ASUS warns above 9.2 A)', 'A', 7.2],
  ['gpu.pins_idle', 'ASUS Power Detector+: 12V pins of the graphics card without current while the others carry much', '', 0],
  ['gpu.connector_power', 'ASUS Power Detector+: power through the graphics card\'s 12V-2x6 connector', 'W', 482],
  ['disk.temp', 'Drives: temperature of the hottest', '°C', 47],
  ['disk.temp_load', 'Drives: temperature of the one closest to its limit, in percent of the limit', '%', 58],
  ['disk.fault', 'Drives: 1 while one reports bad health, else 0', ''], ['disk.used', 'Drives: how full the fullest volume is', '%', 67],
  ['net.down', 'Network: download speed, all adapters together', 'Mbit/s', 12], ['net.up', 'Network: upload speed, all adapters together', 'Mbit/s', 12],
  ['wt.speed', 'Speed', 'km/h'], ['wt.altitude', 'Altitude', 'm'], ['wt.rpm', 'Engine speed', 'RPM'],
  ['aio.coolant_temp', 'AIO coolant temperature', '°C', 31.5], ['aio.pump_rpm', 'AIO pump speed', 'RPM', 2650], ['aio.fan_rpm', 'AIO radiator fan speed', 'RPM', 1180],
  ['audio.level', 'Sound: loudness of what the PC plays', '', 0.4], ['audio.peak', 'Sound: peak level', '', 0.6], ['audio.band.1', 'Sound: band 1 of 16 (30 Hz to 44 Hz)', '', 0.2],
  ['media.playing', 'Media: 1 while the song or video plays, 0 when paused', '', 1],
  ['game.fps', 'Frame rate of the app in front (while measured: the OSD shows it, or osd.fps_signals is on)', 'fps'],
];
for (const [name, , , v] of COMMON) if (v !== undefined) signals[name] = v;
signals['stream.viewers'] = 12;

export const PC = { signals, sensors, catalog: COMMON.map(([name, description, unit]) => ({ name, description, unit, range: [0, 100] })) };
export const PC_GAMES = { games: [{ id: 'wt', name: 'War Thunder' }] };
