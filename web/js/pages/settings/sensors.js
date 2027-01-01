// @ts-check
// Settings › This PC › Sensor sources: where Candela reads temperatures, clocks,
// loads and power from. A change restarts the hardware monitor, so the changes
// wait for the card's Apply and restart it once. (The graphics cards' names and
// order are on the Monitor page, pages/sensors-cards.js.)

import { html, nothing } from '../../base/lit.js';
import { humanize } from '../../lib/format.js';
import { isObj } from '../../lib/util.js';
import '../../kit/input.js';
import '../../kit/number.js';
import '../../kit/button.js';
import { row, switchRow, val, valueRow } from './board.js';
import { status } from '../../state.js';
import { t as words, here, optional, settings, stage, value } from './store.js';
import { messages } from '../../lib/i18n.js';
import { api, reportError, toast } from '../../core.js';

const tr = messages('settings.sensors', {
  sources: 'Sensor sources',
  more: 'More sources',
  moreText: 'Sensor sources for one product, such as Thermal Grizzly’s WireView Pro II, come as modules: turn one on and its settings show here.',
  modules: 'Modules',
  older: 'Sensor settings',
  hwmonText: 'CPU, motherboard, NVMe, memory and fan-controller sensors on Linux.',
  nvml: 'NVIDIA graphics',
  nvmlText: 'Temperatures, clocks, power and load through NVML.',
  gpuCounters: 'AMD and Intel graphics',
  gpuCountersText: 'Windows’ own counters for AMD and Intel graphics cards, and AMD’s driver for their hot spot and memory temperatures.',
  drives: 'Drives',
  drivesText: 'How much they read and write, how full the volumes are, and on Windows the temperature and health (on Linux the temperature comes from hwmon). A hard disk that rests isn’t woken: it keeps its last value.',
  network: 'Network',
  networkText: 'What each network adapter receives and sends. Virtual adapters aren’t counted: their traffic goes through a real one.',
  system: 'CPU and memory load',
  systemText: 'How busy the processor and the memory are.',
  pawnio: 'CPU temperature',
  pawnioText: 'Through PawnIO: reads the CPU temperature on Windows itself, without HWiNFO or LibreHardwareMonitor (AMD Ryzen, Threadripper, EPYC; Intel Core). Needs PawnIO and administrator rights.',
  hwinfoText: 'Reads HWiNFO’s shared memory on Windows. Turn on shared memory support in HWiNFO.',
  lhmText: 'The address of its web server’s data. Leave it empty to skip it.',
  wireviewText: 'Thermal Grizzly’s graphics card power meter over USB, found by itself.',
  wireviewPort: 'WireView serial port',
  wireviewPortText: 'Only needed when it isn’t found by itself, for example COM5 or /dev/ttyACM0.',
  asusPowerText: 'The power on each pin of an ASUS ROG Astral graphics card’s connector. Needs experimental drivers (Modules).',
  superio: 'Motherboard sensors',
  superioText: 'Fan speeds, temperatures and voltages from the motherboard’s Super I/O chip on Windows. Needs PawnIO, administrator rights, experimental drivers and the motherboard fans module (Modules).',
  findItself: 'Find it by itself',
  // Tries again a port that answered nothing three times and was left alone.
  lookAgain: 'Look again',
  lookingAgain: 'Looking for the WireView again',
});

/** The sources: which settings key, id of the row, title, and text. */
const SOURCES = /** @type {const} */ ([
  ['hwmon', 'hwmon', 'Linux hwmon', tr('hwmonText')],
  ['nvml', 'nvml', tr('nvml'), tr('nvmlText')],
  ['gpu_counters', 'gpu-counters', tr('gpuCounters'), tr('gpuCountersText')],
  ['system', 'system-load', tr('system'), tr('systemText')],
  ['drives', 'drives', tr('drives'), tr('drivesText')],
  ['network', 'network-speed', tr('network'), tr('networkText')],
  ['pawnio_cpu', 'pawnio-cpu', tr('pawnio'), tr('pawnioText')],
  ['hwinfo', 'hwinfo', 'HWiNFO', tr('hwinfoText')],
  ['lhm_url', 'lhm', 'LibreHardwareMonitor', tr('lhmText')],
  ['wireview', 'wireview', 'WireView Pro II', tr('wireviewText')],
  ['wireview_port', 'wireview-port', tr('wireviewPort'), tr('wireviewPortText')],
  ['asus_power', 'asus-power', 'ASUS Power Detector+', tr('asusPowerText')],
  ['superio', 'superio', tr('superio'), tr('superioText')],
]);
/** Text fields that are empty when not set. */
const PLACEHOLDER = /** @type {Record<string, string>} */ ({ lhm_url: 'http://127.0.0.1:8085/data.json', wireview_port: tr('findItself') });
/** Sources of one system: shown on no other. */
const PLATFORM = /** @type {Record<string, string>} */ ({
  hwmon: 'linux', gpu_counters: 'windows', pawnio_cpu: 'windows', hwinfo: 'windows', superio: 'windows',
});
/** Sources a module brings: shown once it is on. */
const MODULE = /** @type {Record<string, string>} */ ({ wireview: 'wireview', wireview_port: 'wireview' });

/**
 * A row for one source: a switch, or a field for an address or a port.
 * @param {string} key @param {string} id @param {string} heading @param {string} text
 */
function sourceRow(key, id, heading, text) {
  const path = ['sensors', key];
  const v = value(path);
  const saved = settings.value?.sensors?.[key];
  if (typeof saved === 'boolean' || typeof v === 'boolean') return switchRow({ id, path, heading, help: text, group: 'sensors' });
  const off = !here();
  return row({
    id, heading, help: text,
    content: typeof saved === 'number'
      ? html`<cd-number label=${heading} hide-label .value=${v} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => stage('sensors', id, path, /** @type {any} */ (e.currentTarget).value)}></cd-number>`
      : html`<cd-input class="grow" label=${heading} hide-label nullable private="parts" .value=${v ?? ''} placeholder=${PLACEHOLDER[key] ?? words('notSet')} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => {
          const t = /** @type {any} */ (e.currentTarget).value;
          stage('sensors', id, path, typeof t === 'string' && t.trim() ? t.trim() : null);
        }}></cd-input>${key === 'wireview_port' && !off ? html`<cd-button small label=${tr('lookAgain')} @click=${lookAgain}></cd-button>` : nothing}`,
  });
}

/** Starts the sources afresh: a WireView port left alone after it answered nothing is tried again. */
async function lookAgain() {
  try {
    await api.post('/api/sensors/look-again', {});
    toast(tr('lookingAgain'));
  } catch (e) { reportError(e); }
}

/** The Sensor sources card's rows. */
export function sourceRows() {
  const s = settings.value?.sensors;
  if (!isObj(s)) return row({ id: 'nvml', heading: tr('sources'), content: val(words('older', { what: tr('older') }), { dim: true }) });
  const known = new Set(/** @type {string[]} */ (SOURCES.map(([k]) => k)));
  const platform = status.value?.platform;
  const shown = SOURCES.filter(([k]) => k in s && (!MODULE[k] || optional(MODULE[k])) && (!PLATFORM[k] || !platform || PLATFORM[k] === platform));
  // Sources of a newer service, under their own names.
  const extra = Object.keys(s).filter((k) => !known.has(k));
  return html`${shown.map(([k, id, title, text]) => sourceRow(k, id, title, text))}
    ${extra.map((k) => valueRow({ id: `sensors-${k}`, heading: humanize(k), path: ['sensors', k], group: 'sensors' }))}
    ${optional('wireview') ? nothing : row({
      id: 'more-sources', heading: tr('more'), help: tr('moreText'),
      content: html`<cd-button small href="#/modules" label=${tr('modules')}></cd-button>`,
    })}`;
}
