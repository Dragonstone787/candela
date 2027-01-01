// @ts-check
// The readings of this PC by device (no DOM): one device per part of the PC
// (`part_key` of GET /api/signals; docs/develop/api/sensors.md, Parts), each with a few main
// readings in a fixed order, the other useful ones, and the details nobody looks
// for by name: single pins and cores, voltages, limits, raw board words, update
// rates. <cd-reading-picker> (kit/reading-picker.js), Home and the screen
// designer's data browser show them.
//
// A common value (`gpu.temp`) and the sensor it is read from are one reading: the
// common value stands for both, on the device it is read from (the first graphics
// card, as crates/candela-sensors/src/aliases.rs chooses it), and the sensor is in
// its `twins`. What was chosen before keeps its name: withChosen() puts the
// twin in its place. The groups don't depend on values that go up and down (a
// fan counts as turning once it was seen turning), so nothing moves while a list
// is open. Search (searchReadings) finds everything, also what no group shows.
//
// Which reading is which goes by the ids and the service's own English names
// (`title`, `label`, `group`); only `name` and a device's name are in the language
// on show (lib/reading-names.js). Search finds both.

import { messages } from './i18n.js';
import { dataCategory, measureOf } from './lcd-data.js';
import { partName, sensorNameOf, valueName } from './reading-names.js';
import { signalOptions } from './signals.js';

/**
 * A reading: the item signalOptions() gives, with a short plain `name` that is its
 * own on its device.
 * @typedef {{
 *   value: string, name: string, title?: string, label?: string, detail?: string, group?: string, unit?: string, kind?: string,
 *   range?: number[], sensor?: boolean, now?: number, most?: number, at?: number, part?: string, hardware?: string,
 *   section?: string, category?: string, text?: boolean, builtin?: string,
 *   twins?: Item[], device?: string, deviceName?: string, from?: string[],
 * }} Item
 */

/**
 * What a device is; also which picture it has (lib/part-drawings.js).
 * @typedef {'processor' | 'graphics_card' | 'power' | 'cooling' | 'fans' | 'board' | 'memory' | 'storage' | 'network'
 *   | 'calculated' | 'sound' | 'frames' | 'game' | 'device' | 'builtin' | 'other' | 'rates'} DeviceKind
 */

/**
 * @typedef {{ key: string, name: string, kind: DeviceKind, main: Item[], more: Item[], detail: Item[] }} ReadingDevice
 */

/** The kinds in the order the devices are listed. */
const KINDS = /** @type {DeviceKind[]} */ (['builtin', 'processor', 'graphics_card', 'power', 'cooling', 'fans', 'board', 'memory', 'storage',
  'network', 'calculated', 'frames', 'game', 'sound', 'device', 'other', 'rates']);

const t = messages('shell.readings', {
  'kind.processor': 'Processor',
  'kind.graphics_card': 'Graphics card',
  'kind.power': 'Power',
  'kind.cooling': 'Cooler',
  'kind.fans': 'Fans',
  'kind.board': 'Motherboard',
  'kind.memory': 'Memory',
  'kind.storage': 'Storage',
  'kind.network': 'Network',
  'kind.calculated': 'Calculated sensors',
  'kind.sound': 'Sound and media',
  'kind.frames': 'Frame rate',
  'kind.game': 'Game',
  'kind.device': 'Device',
  'kind.builtin': 'Built in',
  'kind.other': 'Other values',
  'kind.rates': 'Update rates',
  temperature: 'Temperature',
  hotspot: 'Hot spot',
  memoryTemperature: 'Memory temperature',
  load: 'Load',
  memoryUsed: 'Memory used',
  clock: 'Clock',
  memoryClock: 'Memory clock',
  power: 'Power',
  fanSpeed: 'Fan speed',
  highestPin: 'Highest pin current',
  idlePins: 'Pins without current',
  voltage: 'Voltage',
  totalCurrent: 'Total current',
  used: 'Used',
  coolant: 'Coolant temperature',
  pump: 'Pump speed',
  radiatorFan: 'Fan speed',
  coreVoltage: 'Core voltage',
  powerOfLimit: 'Power, % of its limit',
  connectorPower: 'Power at the connector',
  cablePower: 'Power through the cable',
  cableCurrent: 'Current through the cable',
  cableVoltage: 'Voltage at the cable',
  cablePin: 'Highest pin current of the cable',
  imbalance: 'Busiest pin above the average',
  hottest: 'Hottest temperature',
  fault: 'Fault',
  loudness: 'Loudness',
  peak: 'Peak level',
  beat: 'Beat',
  bass: 'Bass',
  mid: 'Mid',
  treble: 'Treble',
  playing: 'Playing',
  fps: 'Frame rate',
  frameTime: 'Frame time',
  low1: '1 % low',
  low01: '0.1 % low',
  temperatureOfLimit: 'Temperature, % of its limit',
  driveHealth: 'Health warning',
  fullest: 'Fullest volume',
  lowestBattery: 'Lowest battery',
  wholePc: 'Whole PC',
  read: 'Read',
  write: 'Write',
  download: 'Download',
  upload: 'Upload',
  // Two readings of one name on a device ("GPU core"): with what each measures.
  'as.temperature': '{name} temperature',
  'as.fan': '{name} fan speed',
  'as.voltage': '{name} voltage',
  'as.current': '{name} current',
  'as.power': '{name} power',
  'as.clock': '{name} clock',
  'as.load': '{name} load',
  'as.data': '{name} data',
  'as.throughput': '{name} throughput',
  'as.energy': '{name} energy',
});

/** @param {DeviceKind} kind */
export const deviceKindName = (kind) => t(`kind.${kind}`);

/** The most main readings of a device (a graphics card has ten that count). */
const MAIN = 8;

/** The id of a sensor's signal, without `sensor:`; '' for a common value. @param {{ value: string }} it */
const idOf = (it) => (it.value.startsWith('sensor:') ? it.value.slice(7) : '');
/** What a reading measures. @param {any} it */
const measure = (it) => measureOf(it.unit || '', it.kind);

/**
 * Which sensors: by the id, and where that isn't enough by the label and the kind.
 * `many`: the common value is made of all of them (an average, the highest).
 * @typedef {{ id: RegExp, label?: RegExp, kind?: string, many?: boolean }} Match
 */
/** @param {RegExp} id @param {RegExp} [label] @param {string} [kind] @param {boolean} [many] @returns {Match} */
const m = (id, label, kind, many = false) => ({ id, label, kind, many });
/** @param {Match} x @param {any} it */
const fits = (x, it) => x.id.test(idOf(it)) && (!x.label || x.label.test(String(it.title || ''))) && (!x.kind || it.kind === x.kind);

const HWINFO = /^hwinfo\//;
const AMD = /^hwmon\/amdgpu[^/]*\//;
const LHM_GPU = /^lhm\/gpu-/;
const LHM_CPU = /^lhm\/(amd|intel)cpu\//;

/**
 * The sensors each common value is read from, the first that is there first, as
 * the service chooses (crates/candela-sensors/src/aliases.rs).
 * @type {Record<string, Match[]>}
 */
const FROM = {
  'cpu.temp': [
    m(/^pawnio\/cpu\/(tdie|package)$/), m(/^pawnio\/cpu\/tctl$/),
    m(/^hwmon\/(k10temp|zenpower)/, /^Tdie$/), m(/^hwmon\/coretemp/, /^Package id/, '', true),
    m(/^hwmon\/(k10temp|zenpower)/, /^Tctl$/), m(/^hwmon\/coretemp/, /^Core /, '', true),
    m(HWINFO, /^CPU (\(Tctl\/Tdie\)|Package)$/, 'temperature'), m(HWINFO, /^CPU (\(Tctl\)|Tctl|\(Tdie\))$/, 'temperature'),
    m(LHM_CPU, /^(Core \(Tctl\/Tdie\)|CPU Package)$/, 'temperature'), m(LHM_CPU, /^Core \((Tctl|Tdie)\)$/, 'temperature'),
  ],
  'cpu.load': [m(/^system\/cpu\/load$/), m(HWINFO, /^Total CPU Usage$/), m(LHM_CPU, /^CPU Total$/, 'load')],
  'cpu.power': [
    m(/^powercap\/[^:/]+:\d+\/power$/, undefined, '', true), m(/^hwmon\/zenpower/, /^SVI2_P_(Core|SoC)$/, 'power', true),
    m(HWINFO, /^CPU Package Power$/), m(LHM_CPU, /^(CPU )?Package$/, 'power'),
  ],
  'cpu.clock': [m(/^system\/cpu\/clock$/), m(HWINFO, /^Core Clocks \(avg\)$/), m(LHM_CPU, /^Cores \(Average\)$/, 'clock')],
  'gpu.temp': [
    m(/^nvml\/[^/]+\/temp$/), m(/^d3dkmt\/[^/]+\/temp$/), m(AMD, /^Edge$/, 'temperature'), m(/^hwmon\/nouveau[^/]*\/temp1$/),
    m(HWINFO, /^GPU Temperature$/), m(LHM_GPU, /^GPU Core$/, 'temperature'),
  ],
  'gpu.hotspot': [
    m(/^nvml\/[^/]+\/hotspot$/), m(/^adl\/[^/]+\/hotspot$/), m(AMD, /^Junction/, 'temperature'),
    m(HWINFO, /^GPU Hot Spot Temperature$/), m(LHM_GPU, /^GPU Hot Spot$/, 'temperature'),
  ],
  'gpu.vram_temp': [
    m(/^nvml\/[^/]+\/vram_temp$/), m(/^adl\/[^/]+\/vram_temp$/), m(AMD, /^Memory$/, 'temperature'),
    m(HWINFO, /^GPU Memory Junction Temperature$/), m(LHM_GPU, /^GPU Memory Junction$/, 'temperature'),
  ],
  'gpu.load': [
    m(/^nvml\/[^/]+\/load$/), m(/^adl\/[^/]+\/load$/), m(/^hwmon\/amdgpu[^/]*\/gpu_busy$/),
    m(HWINFO, /^GPU Core Load$/), m(LHM_GPU, /^GPU Core$/, 'load'),
  ],
  'gpu.power': [
    m(/^nvml\/[^/]+\/power$/), m(/^adl\/[^/]+\/board_power$/), m(/^adl\/[^/]+\/power$/), m(/^hwmon\/(amdgpu|nouveau)[^/]*\/power1$/),
    m(HWINFO, /^(GPU Power|Total Board Power( \(TBP\))?)$/, 'power'), m(LHM_GPU, /^GPU Package$/, 'power'), m(LHM_GPU, /^GPU Power$/, 'power'),
  ],
  'gpu.power_load': [m(/^d3dkmt\/[^/]+\/power_load$/)],
  'gpu.clock': [
    m(/^nvml\/[^/]+\/clock_graphics$/), m(/^d3dkmt\/[^/]+\/clock_graphics$/), m(/^hwmon\/amdgpu[^/]*\/freq1$/),
    m(HWINFO, /^GPU Clock$/), m(LHM_GPU, /^GPU Core$/, 'clock'),
  ],
  'gpu.vram_load': [m(/^nvml\/[^/]+\/vram_load$/), m(HWINFO, /^GPU Memory Usage$/, 'load'), m(LHM_GPU, /^GPU Memory$/, 'load')],
  'gpu.fan': [
    m(/^nvml\/[^/]+\/fan\d*$/, undefined, '', true), m(/^adl\/[^/]+\/fan$/), m(/^hwmon\/(amdgpu|nouveau)[^/]*\/pwm1$/),
    m(HWINFO, /^GPU Fan/, 'load', true), m(LHM_GPU, /^GPU Fan/, 'load', true),
  ],
  'gpu.pin_current_max': [m(/^asus_power\/[^/]+\/current_max$/)],
  'gpu.pins_idle': [m(/^asus_power\/[^/]+\/pins_idle$/)],
  'gpu.connector_power': [m(/^asus_power\/[^/]+\/power$/)],
  'mem.load': [m(/^system\/mem\/load$/), m(HWINFO, /^Physical Memory Load$/), m(/^lhm\/ram\/load\//, /^Memory$/)],
  'wireview.power': [m(/^wireview\/[^/]+\/power$/), m(/^hwmon\/wireview[^/]*\/power1$/)],
  'wireview.current': [m(/^wireview\/[^/]+\/current$/), m(/^hwmon\/wireview[^/]*\/curr7$/)],
  'wireview.voltage': [m(/^wireview\/[^/]+\/voltage$/), m(/^hwmon\/wireview[^/]*\/in6$/)],
  'wireview.current_max': [m(/^wireview\/[^/]+\/pin\d_current$/, undefined, '', true), m(/^hwmon\/wireview[^/]*\/curr[1-6]$/, undefined, '', true)],
  'wireview.temp': [m(/^wireview\/[^/]+\/temp_/, undefined, '', true), m(/^hwmon\/wireview[^/]*\/temp/, undefined, '', true)],
  // Made of the pins, or 0 and 1 from a bit mask: on the same device, but no reading's twin.
  'wireview.imbalance': [m(/^wireview\/[^/]+\/pin\d_current$/, undefined, '', true)],
  'wireview.fault': [m(/^wireview\/[^/]+\/fault_status$/, undefined, '', true)],
  'disk.temp': [
    m(/^drive\/[^/]+\/temp$/, undefined, '', true), m(/^hwmon\/(nvme|drivetemp)[^/]*\/temp1$/, undefined, '', true),
    m(HWINFO, /^Drive Temperature$/, 'temperature', true), m(/^lhm\/(nvme|ssd|hdd)\//, /^(Composite )?Temperature$/, 'temperature', true),
  ],
  'disk.used': [m(/^volume\/[^/]+\/used$/, undefined, '', true)],
  'disk.temp_load': [m(/^drive\/[^/]+\/temp$/, undefined, '', true), m(/^hwmon\/(nvme|drivetemp)[^/]*\/temp1$/, undefined, '', true)],
  'disk.fault': [m(/^drive\/[^/]+\/warning$/, undefined, '', true)],
  'disk.read': [m(/^drive\/[^/]+\/read$/, undefined, '', true)],
  'disk.write': [m(/^drive\/[^/]+\/write$/, undefined, '', true)],
  'net.down': [m(/^net\/[^/]+\/down$/, undefined, '', true)],
  'net.up': [m(/^net\/[^/]+\/up$/, undefined, '', true)],
};
/** Common values made of more than one reading whatever there is of them. */
const NEVER_TWIN = new Set(['wireview.imbalance', 'wireview.fault', 'wireview.current_max', 'disk.temp_load', 'disk.fault']);
/** Common values of all devices of a kind together (the hottest drive, all downloads): the one device's where there is one, else on their own. */
const TOGETHER = /^(disk|net)\./;

/** Short names of the common values that aren't main readings of their device (or are named otherwise there). */
const COMMON = /** @type {Record<string, Parameters<typeof t>[0]>} */ ({
  'cpu.temp': 'temperature', 'cpu.load': 'load', 'cpu.power': 'power', 'cpu.clock': 'clock',
  'gpu.temp': 'temperature', 'gpu.hotspot': 'hotspot', 'gpu.vram_temp': 'memoryTemperature', 'gpu.load': 'load', 'gpu.power': 'power',
  'gpu.power_load': 'powerOfLimit', 'gpu.clock': 'clock', 'gpu.vram_load': 'memoryUsed', 'gpu.fan': 'fanSpeed',
  'gpu.pin_current_max': 'highestPin', 'gpu.pins_idle': 'idlePins', 'gpu.connector_power': 'connectorPower', 'mem.load': 'used',
  'wireview.power': 'cablePower', 'wireview.current': 'cableCurrent', 'wireview.voltage': 'cableVoltage', 'wireview.current_max': 'cablePin',
  'wireview.imbalance': 'imbalance', 'wireview.temp': 'hottest', 'wireview.fault': 'fault',
  'disk.temp': 'hottest', 'disk.temp_load': 'temperatureOfLimit', 'disk.fault': 'driveHealth', 'disk.used': 'fullest',
  'disk.read': 'read', 'disk.write': 'write', 'net.down': 'download', 'net.up': 'upload', 'battery.lowest': 'lowestBattery', 'pc.power': 'wholePc',
  'aio.coolant_temp': 'coolant', 'aio.pump_rpm': 'pump', 'aio.fan_rpm': 'radiatorFan',
  'audio.level': 'loudness', 'audio.peak': 'peak', 'audio.beat': 'beat', 'audio.bass': 'bass', 'audio.mid': 'mid', 'audio.treble': 'treble',
  'media.playing': 'playing', 'game.fps': 'fps', 'game.frame_time': 'frameTime', 'game.fps_low_1': 'low1', 'game.fps_low_01': 'low01',
});

/**
 * A device's main readings, in order: a common value, or the sensors that measure
 * the same on a device that has none. `all`: each of them, named as it is.
 * @typedef {{ name?: Parameters<typeof t>[0], common?: string[], from?: Match[], test?: (it: any) => boolean, all?: number }} Role
 */
/** @param {Parameters<typeof t>[0]} name @param {string[]} common @param {Match[]} [more] @returns {Role} */
const role = (name, common, more = []) => ({ name, common, from: [...common.flatMap((c) => FROM[c] || []), ...more] });

const ANY = /./;
/** Temperatures and fans a motherboard's chip counts but nobody named. */
const UNNAMED = /^(aux ?tin|tmpin|temp(erature)?|virtual|source|byte temperature|smbus master|calibrated|peci agent|fan)[\s#_-]*\d*$/i;
/** @param {any} it */
const isFan = (it) => measure(it) === 'fan';
/** A fan that turns, or did since the service started: a board counts its empty headers too. @param {any} it */
const turns = (it) => isFan(it) && Math.max(it.most ?? 0, it.now ?? 0) > 0;
/** @param {any} it */
const isTemp = (it) => measure(it) === 'temperature';

/** @type {Partial<Record<DeviceKind, Role[]>>} */
const ROLES = {
  processor: [role('temperature', ['cpu.temp']), role('load', ['cpu.load']), role('power', ['cpu.power']), role('clock', ['cpu.clock'])],
  graphics_card: [
    role('temperature', ['gpu.temp']),
    role('hotspot', ['gpu.hotspot']),
    role('memoryTemperature', ['gpu.vram_temp']),
    role('load', ['gpu.load']),
    role('memoryUsed', ['gpu.vram_load'], [m(/\/vram_used$/), m(ANY, /^(GPU Memory Allocated|GPU Memory Used|D3D Dedicated Memory Used)$/)]),
    role('clock', ['gpu.clock']),
    role('memoryClock', [], [m(/^nvml\/[^/]+\/clock_memory$/), m(ANY, /^(GPU )?Memory( clock)?$/i, 'clock')]),
    role('power', ['gpu.power'], [m(ANY, /^board power$/i, 'power')]),
    role('fanSpeed', ['gpu.fan'], [m(/^d3dkmt\/[^/]+\/fan_rpm$/), m(ANY, undefined, 'fan', true)]),
    role('highestPin', ['gpu.pin_current_max', 'wireview.current_max']),
  ],
  power: [
    role('power', ['wireview.power'], [m(/\/output_power$/), m(ANY, /^(output|total) power$|^power (\(sum\)|total)$/i, 'power')]),
    role('voltage', ['wireview.voltage'], [m(ANY, /^average voltage$/i)]),
    role('totalCurrent', ['wireview.current'], [m(ANY, /^total current$/i)]),
    role('highestPin', ['wireview.current_max']),
    { test: isTemp, all: 4 },
    { test: isFan, all: 2 },
    { test: (it) => /efficiency|input power/i.test(it.title || ''), all: 2 },
  ],
  cooling: [
    role('coolant', ['aio.coolant_temp'], [m(ANY, /coolant|liquid|water/i, 'temperature')]),
    role('pump', ['aio.pump_rpm'], [m(ANY, /pump/i, 'fan')]),
    role('radiatorFan', ['aio.fan_rpm']),
    { test: isFan, all: 4 },
    { test: isTemp, all: 3 },
    { test: (it) => /flow|level/i.test(it.title || ''), all: 2 },
  ],
  fans: [{ test: turns, all: 6 }, { test: isTemp, all: 4 }],
  board: [
    { test: (it) => isTemp(it) && !UNNAMED.test(String(it.title || '')), all: 4 },
    { test: turns, all: 6 },
  ],
  memory: [role('used', ['mem.load']), { test: (it) => /memory (used|available)$/i.test(it.title || ''), all: 2 }, { test: isTemp, all: 5 }],
  storage: [
    role('temperature', ['disk.temp'], [m(ANY, /^(composite|(drive )?temperature( 1)?)$/i, 'temperature'), m(ANY, undefined, 'temperature', true)]),
    role('read', ['disk.read']),
    role('write', ['disk.write']),
    { test: (it) => measure(it) === 'throughput', all: 2 },
    { test: (it) => measure(it) === 'load', all: 4 },
    { test: (it) => measure(it) === 'data', all: 4 },
  ],
  network: [role('download', ['net.down']), role('upload', ['net.up']), { test: (it) => measure(it) === 'throughput', all: 3 }, { test: (it) => measure(it) === 'load', all: 1 }, { test: isTemp, all: 2 }],
};
/** What comes first on a device without roles, and in "More readings". */
const ORDER = ['temperature', 'load', 'power', 'fan', 'clock', 'data', 'throughput', 'current', 'voltage', 'energy'];
/** @param {any} it */
const rank = (it) => { const i = ORDER.indexOf(measure(it)); return i < 0 ? ORDER.length : i; };

/** Single pins, cores and rails, raw words, limits and counters. */
const DETAIL_ID = /^system\/cpu\/\d+\/|\/pin\d+_|\/board_w\d+$|\/(power_limit|psu_cap|fault_status)$|\/power\d+_cap$|\/pcie_[^/]+$|\/update_rate$|^powercap\/[^/]+:\d+:\d+\//;
const DETAIL_LABEL = /\bpins? ?#?\d|\b(core|ccd|tccd|ccx|thread|vid)s? ?#?\d|\b[pe]-core\b|\brail\b|\(word \d+\)|\blimit\b|^SVI2|^peci|^smbus master|^calibrated|^byte temperature|\bsense\b|\bband \d+ of\b/i;
/** @param {any} it @param {DeviceKind} kind */
function isDetail(it, kind) {
  const id = idOf(it);
  if (DETAIL_ID.test(id)) return true;
  if (/^audio\.band\./.test(it.value)) return true;
  if (!it.sensor || kind === 'calculated') return false;
  const label = String(it.title || '');
  if (DETAIL_LABEL.test(label)) return true;
  if (measure(it) === 'voltage') return !(kind === 'graphics_card' && /\/voltage$/.test(id));
  if (kind === 'board' && isTemp(it) && UNNAMED.test(label)) return true;
  return kind === 'graphics_card' && /^hwinfo\/|^lhm\//.test(id) && it.kind === 'other';
}

/** @param {any} it */
const isRate = (it) => /^candela\/.*\/update_rate$/.test(idOf(it));

/** The graphics cards' sources, the one that gives the common values first (aliases.rs). */
const GPU_SOURCES = [/^nvml\//, /^d3dkmt\//, /^adl\//, /^hwmon\/amdgpu/, /^hwmon\/nouveau/, HWINFO, /^lhm\//];
const INTEGRATED = /integrated|\buhd\b|\biris\b|radeon(\(tm\))? graphics|vega \d+ graphics/i;

/**
 * Where a graphics card comes: smaller first. The first has the common values.
 * @param {{ key: string, items: any[] }} d
 */
function cardRank(d) {
  let src = GPU_SOURCES.length, integrated = 1, vram = 0;
  for (const it of d.items) {
    const id = idOf(it);
    const i = GPU_SOURCES.findIndex((re) => re.test(id));
    if (i < 0) continue;
    src = Math.min(src, i);
    if (!INTEGRATED.test(it.hardware || '')) integrated = 0;
    if (/\/vram_total$/.test(id)) vram = Math.max(vram, it.now ?? 0);
  }
  const numbers = (d.key.match(/\d+/g) || []).slice(-3).map(Number);
  const place = numbers.reduce((a, n) => a * 1024 + n, 0);
  // NVML counts by the place in the PC alone; the others by the memory first.
  return src === 0 ? [0, 0, 0, place] : [src, integrated, -vram, place];
}
/** @param {number[]} a @param {number[]} b */
const compare = (a, b) => { const i = a.findIndex((x, k) => x !== b[k]); return i < 0 ? 0 : a[i] - b[i]; };

/** What a device is, by its key and what it reports. @param {string} key @param {any[]} items @returns {DeviceKind} */
function kindOf(key, items) {
  if (key === 'cpu') return 'processor';
  if (key.startsWith('gpu:')) return 'graphics_card';
  if (key === 'memory' || key === 'board' || key === 'calculated') return key;
  if (key.startsWith('drive:') || key === 'volumes') return 'storage';
  if (key.startsWith('net:')) return 'network';
  const id = idOf(items[0]);
  if (/^calc\//.test(id)) return 'calculated';
  if (GPU_SOURCES.slice(0, 5).some((re) => re.test(id)) || /^asus_power\//.test(id)) return 'graphics_card';
  if (/^wireview\/|^hwmon\/wireview/.test(id)) return 'power';
  if (/^hwmon\/(nvme|drivetemp)/.test(id)) return 'storage';
  const has = (/** @type {(it: any) => boolean} */ f) => items.some(f);
  const said = (/** @type {RegExp} */ re) => has((it) => re.test(String(it.title || '')));
  if (key.startsWith('dev:')) {
    if (said(/coolant|liquid|\bpump\b/i)) return 'cooling';
    if (said(/\brail\b|output power|efficiency/i)) return 'power';
    return has((it) => measure(it) === 'fan') ? 'fans' : 'device';
  }
  const cat = dataCategory({ name: items[0].value, hardware: items[0].hardware || items[0].group, sensor: true }).cat;
  const kind = /** @type {Record<string, DeviceKind>} */ ({
    cpu: 'processor', gpu: 'graphics_card', memory: 'memory', storage: 'storage', network: 'network', aio: 'cooling', cooling: 'fans', power: 'power', board: 'board',
  })[cat];
  // The service has told the motherboard's chips already: what it left out isn't one.
  if (kind === 'board' && key.startsWith('src:')) return 'other';
  return kind || (said(/coolant|liquid/i) ? 'cooling' : 'other');
}

/** Where a value that is no sensor goes, by the start of its name. @type {[RegExp, string, DeviceKind][]} */
const PLACES = [
  [/^cpu\./, 'cpu', 'processor'], [/^gpu\./, 'gpu', 'graphics_card'], [/^(mem|ram|memory)\./, 'memory', 'memory'],
  [/^wireview\./, 'wireview', 'power'], [/^psu\./, 'psu', 'power'], [/^aio\./, 'aio', 'cooling'], [/^fan\./, 'fan', 'fans'],
  [/^(board|sys|system)\./, 'board', 'board'], [/^disk\./, 'disk', 'storage'], [/^net\./, 'net', 'network'],
  [/^(audio|media)\./, 'sound', 'sound'], [/^game\./, 'frames', 'frames'],
];

/** Whether a sensor's name says already what it measures: the service's own, or the one it has on its device. @param {Item} it */
function saysKind(it) {
  const kind = (it.label || '').split(' ')[0];
  const said = it.name === sensorNameOf(it.value, it.title || '') ? it.title || '' : it.name;
  return said.toLowerCase().includes(kind) || it.name.toLowerCase().includes(t(/** @type {any} */ (`as.${it.kind}`), { name: '' }).replace(/^[\s:]+/, '').split(' ')[0].toLowerCase());
}

/**
 * Names that a device has more than once get what tells them apart: the kind
 * ("GPU core" as "GPU core load"), the hardware, then a number.
 * @param {Item[]} items
 */
function nameApart(items) {
  /** @param {(it: Item) => string} make */
  const round = (make) => {
    /** @type {Map<string, Item[]>} */
    const by = new Map();
    for (const it of items) by.set(it.name.toLowerCase(), [...(by.get(it.name.toLowerCase()) || []), it]);
    for (const same of by.values()) if (same.length > 1) for (const it of same) if (it.sensor) it.name = make(it);
  };
  round((it) => (it.label && !saysKind(it) ? t(/** @type {any} */ (`as.${it.kind}`), { name: it.name }) : it.name));
  round((it) => (it.hardware && !it.name.includes(it.hardware) ? `${it.name} (${it.hardware})` : it.name));
  const seen = new Map();
  for (const it of items) {
    const k = it.name.toLowerCase();
    const n = (seen.get(k) || 0) + 1;
    seen.set(k, n);
    if (n > 1) it.name = `${it.name} #${n}`;
  }
}

/** The plain name of a value that isn't a main reading. @param {any} it */
function plainName(it) {
  if (it.category) return it.title || it.label || it.value;
  if (it.sensor) return it.title ? sensorNameOf(it.value, it.title) : it.label || it.value;
  const common = COMMON[it.value];
  if (common) return t(common);
  const said = String(it.label || '');
  const text = (/^(Sound|Media): /.test(said) ? valueName(said).replace(/^[^:]*:\s*/, '') : valueName(said)).replace(/\s*\([^()]*\)$/, '').trim();
  return text ? text[0].toUpperCase() + text.slice(1) : it.value;
}

/**
 * Items for a picker (signalOptions(), and a page's own with `section` and
 * `category`) by device, with everything a search finds.
 * @param {any[]} list
 * @returns {{ devices: ReadingDevice[], all: Item[] }} `all`: each item once, those the groups show first.
 */
export function readingIndex(list) {
  /** @type {Map<string, { key: string, name: string, kind: DeviceKind | null, items: Item[] }>} */
  const map = new Map();
  /** @param {string} key @param {string} name @param {DeviceKind | null} kind @param {Item} it */
  const put = (key, name, kind, it) => {
    let d = map.get(key);
    if (!d) map.set(key, (d = { key, name, kind, items: [] }));
    d.items.push(it);
  };
  const items = list.map((it) => /** @type {Item} */ ({ ...it, name: plainName(it) }));
  const sensors = items.filter((it) => it.sensor && !it.category);
  const rated = new Set(sensors.filter((it) => !isRate(it)).map((it) => it.part || it.hardware));
  for (const it of sensors) {
    if (isRate(it) && !rated.has(it.part || it.hardware)) {
      it.name = partName(it.group || '') || it.name;
      put('rates', t('kind.rates'), 'rates', it);
    } else put(it.part || `hw:${it.hardware || it.group}`, partName(it.group || ''), null, it);
  }
  for (const d of map.values()) {
    d.kind ??= kindOf(d.key, d.items);
    if (d.kind === 'calculated') d.name = t('kind.calculated');
  }

  const cards = [...map.values()].filter((d) => d.kind === 'graphics_card').map((d) => ({ d, rank: cardRank(d) })).sort((a, b) => compare(a.rank, b.rank)).map((x) => x.d);
  const coolers = [...map.values()].filter((d) => d.kind === 'cooling');
  const others = [...map.values()].filter((d) => d.kind !== 'graphics_card');
  /** Values nothing on this PC gives now (every common value is always listed): search only. @type {Item[]} */
  const absent = [];
  /** @type {Set<Item>} */
  const twins = new Set();
  /**
   * The sensors a common value is read from and their device: as the service says
   * (`from` of GET /api/signals), else by the rules below.
   * @param {Item} common
   */
  const source = (common) => {
    const name = common.value;
    // The hottest drive is now this one, now another: whether it has others to stand beside, the rules say.
    if (Array.isArray(common.from) && !TOGETHER.test(name)) {
      const ids = new Set(common.from);
      const at = [...cards, ...others].map((d) => ({ d, found: d.items.filter((it) => it.sensor && ids.has(it.value)) })).find((x) => x.found.length);
      return at ? { d: at.d, found: at.found, one: at.found.length === 1 && !NEVER_TWIN.has(name) } : null;
    }
    for (const x of FROM[name] || []) {
      for (const d of [...cards, ...others]) {
        const found = d.items.filter((it) => it.sensor && fits(x, it));
        if (!found.length) continue;
        if (TOGETHER.test(name) && others.some((o) => o !== d && o.items.some((it) => it.sensor && fits(x, it)))) return null;
        return { d, found, one: found.length === 1 && !NEVER_TWIN.has(name) };
      }
    }
    return null;
  };
  /** The screen's cooler reports as itself too: the same where the PC has only one. @param {string} name */
  const cooler = (name) => {
    if (coolers.length !== 1) return null;
    const kind = name === 'aio.coolant_temp' ? /coolant|liquid/i : name === 'aio.pump_rpm' ? /\bpump\b/i : null;
    const found = kind ? coolers[0].items.filter((it) => kind.test(it.title || '') && ['temperature', 'fan'].includes(measure(it))) : [];
    return { d: coolers[0], found, one: found.length === 1 };
  };
  for (const it of items) {
    if (it.sensor && !it.category) continue;
    if (it.category) {
      const section = it.section || it.category;
      put(`x:${section}`, section, 'builtin', it);
      continue;
    }
    const place = PLACES.find(([re]) => re.test(it.value));
    if (!place) {
      const game = it.group && !['Hardware', 'Other', 'Sensors'].includes(it.group);
      if (game) put(`game:${it.value.split('.')[0]}`, String(it.group), 'game', it);
      else put('other', t('kind.other'), 'other', it);
      continue;
    }
    const [, key, kind] = place;
    const from = key === 'aio' ? cooler(it.value) : source(it);
    if (it.now === undefined && !from?.one && !['sound', 'frames'].includes(kind)) {
      absent.push(it);
      continue;
    }
    if (from?.one) {
      it.twins = from.found;
      twins.add(from.found[0]);
    }
    const home = from?.d ?? (key === 'gpu' ? cards[0] : map.get(key));
    put(home?.key ?? key, home?.name ?? t(`kind.${kind}`), kind, it);
  }

  const byKind = (/** @type {{ kind: DeviceKind | null }} */ d) => KINDS.indexOf(/** @type {DeviceKind} */ (d.kind));
  const cardAt = (/** @type {any} */ d) => cards.indexOf(d);
  const devices = [...map.values()].sort((a, b) => byKind(a) - byKind(b) || cardAt(a) - cardAt(b) || a.name.localeCompare(b.name, 'en', { numeric: true }))
    .map((d) => sortOut(d.key, d.name, /** @type {DeviceKind} */ (d.kind), d.items, twins));
  /** @type {Item[]} */
  const all = [];
  for (const g of /** @type {const} */ (['main', 'more', 'detail'])) for (const d of devices) all.push(...d[g]);
  for (const it of [...all]) for (const x of it.twins || []) all.push(Object.assign(x, { device: it.device, deviceName: it.deviceName }));
  all.push(...absent);
  return { devices, all };
}

/** A device's readings in their groups. @param {string} key @param {string} name @param {DeviceKind} kind @param {Item[]} items @param {Set<Item>} twins @returns {ReadingDevice} */
function sortOut(key, name, kind, items, twins) {
  const left = items.filter((it) => !twins.has(it));
  /** @type {Item[]} */
  const main = [];
  const take = (/** @type {Item} */ it) => { main.push(it); left.splice(left.indexOf(it), 1); };
  const roles = ROLES[kind];
  /** What a source of its own (HWiNFO) measures again: a detail. @type {Set<Item>} */
  const again = new Set();
  for (const r of roles || []) {
    if (r.test) {
      const test = r.test;
      const max = Math.min(r.all ?? 1, MAIN - main.length);
      left.filter((it) => it.sensor && !again.has(it) && !isDetail(it, kind) && test(it)).slice(0, Math.max(0, max)).forEach(take);
      continue;
    }
    const common = (r.common || []).map((c) => left.find((it) => it.value === c)).find((it) => !!it);
    let got = common;
    /** Which sensors `got` was chosen by. @type {Match | null} */
    let by = null;
    for (const x of r.from || []) {
      const found = left.filter((it) => it.sensor && fits(x, it));
      // Several pins or cores aren't one reading: only a value made of them is.
      if (!got && found.length && !(x.many && found.every((it) => isDetail(it, kind)))) { got = found[0]; by = x; }
      // The one fan of several keeps its own name.
      if (got && by === x && found.length > 1) { take(got); got = undefined; break; }
      if (got) for (const it of found) if (it !== got && /^(hwinfo|lhm)\//.test(idOf(it))) again.add(it);
    }
    if (got) {
      // The hottest of several drives isn't one drive's temperature.
      if (r.name && !(TOGETHER.test(got.value) && !got.twins)) got.name = t(r.name);
      take(got);
    }
  }
  if (kind === 'graphics_card') for (const it of left) if (/\/voltage$/.test(idOf(it))) it.name = t('coreVoltage');
  const useful = left.filter((it) => !again.has(it) && !isDetail(it, kind));
  if (!roles) {
    // Games, sound, calculated sensors: as listed; another device: by what it measures.
    if (kind === 'device' || kind === 'other' || kind === 'rates') useful.sort((a, b) => rank(a) - rank(b));
    else if (kind !== 'builtin') useful.sort((a, b) => (a.at ?? 0) - (b.at ?? 0));
    for (const it of useful.slice(0, MAIN)) take(it);
  } else useful.sort((a, b) => Number(!!a.sensor) - Number(!!b.sensor) || rank(a) - rank(b));
  const more = useful.filter((it) => !main.includes(it));
  const detail = left.filter((it) => !more.includes(it));
  const all = [...main, ...more, ...detail];
  nameApart(all);
  for (const it of all) Object.assign(it, { device: key, deviceName: name });
  return { key, name: name || deviceKindName(kind), kind, main, more, detail };
}

/**
 * The devices of this PC with their readings, from `GET /api/signals` (and
 * `/api/games` for the games' names).
 * @param {any} signals @param {any} [games]
 * @returns {ReadingDevice[]}
 */
export const readingDevices = (signals, games) => readingIndex(signalOptions(signals, games)).devices;

/**
 * The devices with only what measures one of `only` ("temperature", "fan speed"
 * is `fan`; several with spaces between); all of them without it.
 * @param {ReadingDevice[]} devices @param {string} only
 */
export function onlyReadings(devices, only) {
  if (!only) return devices;
  const f = (/** @type {Item[]} */ list) => list.filter((it) => measures(it, only));
  return devices.map((d) => ({ ...d, main: f(d.main), more: f(d.more), detail: f(d.detail) })).filter((d) => d.main.length + d.more.length + d.detail.length);
}
/** @param {Item} it @param {string} only */
export const measures = (it, only) => !only || only.split(/[\s,]+/).includes(measure(it));

/**
 * The devices as someone who chose `names` sees them: where a chosen sensor is the
 * twin of a common value, it stands in its place, so the choice stays what it is.
 * @param {ReadingDevice[]} devices @param {Iterable<string>} names
 */
export function withChosen(devices, names) {
  const chosen = new Set(names);
  const swap = (/** @type {Item} */ it) => {
    if (chosen.has(it.value)) return it;
    const twin = it.twins?.find((x) => chosen.has(x.value));
    return twin ? { ...twin, name: it.name } : it;
  };
  return devices.map((d) => ({ ...d, main: d.main.map(swap), more: d.more.map(swap), detail: d.detail.map(swap) }));
}

/** Words people search a kind of device by. */
const SAID = /** @type {Partial<Record<string, string>>} */ ({ gpu: 'gpu graphics card', cpu: 'cpu processor' });

/**
 * The readings that have every word of `query` in their names, their device's or
 * their hardware's: those that start with it first, then the main ones before the
 * details (the order of readingIndex().all).
 * @param {Item[]} all @param {string} query
 * @returns {Item[]}
 */
export function searchReadings(all, query) {
  const words = String(query || '').trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return all;
  const q = words.join(' ');
  const starts = (/** @type {Item} */ it) => [it.value, it.name, it.title].some((x) => String(x || '').toLowerCase().startsWith(q));
  const hits = all.filter((it) => {
    const key = String(it.device || it.value).split(/[:.]/)[0];
    const text = `${it.value} ${it.name} ${it.title || ''} ${it.label || ''} ${it.sensor ? '' : valueName(it.label || '')} ${it.group || ''} ${it.category || ''} ${it.hardware || ''} ${it.deviceName || ''} ${SAID[key] || ''}`.toLowerCase();
    return words.every((w) => text.includes(w));
  });
  return [...hits.filter(starts), ...hits.filter((it) => !starts(it))];
}
