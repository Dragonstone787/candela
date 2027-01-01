import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { setLanguage } from '../js/lib/i18n.js';
import { channelName, missingText, metricName, partName, sensorName, sensorNameOf, sourceName, valueName } from '../js/lib/reading-names.js';
import { readingDevices, readingIndex, searchReadings } from '../js/lib/reading-devices.js';
import { signalOptions, signalTitle } from '../js/lib/signals.js';
import readings from '../js/i18n/de/readings.js';
import shell from '../js/i18n/de/shell.js';
import frReadings from '../js/i18n/fr/readings.js';
import frShell from '../js/i18n/fr/shell.js';

const german = () => setLanguage('de', { ...shell, ...readings });
after(() => setLanguage('en'));

/** @type {any} */
const SIGNALS = {
  catalog: [
    { name: 'cpu.temp', description: 'CPU temperature (Tctl/Tdie or package)', unit: '°C', range: [30, 95] },
    { name: 'gpu.temp', description: 'GPU temperature', unit: '°C' },
    { name: 'gpu.load', description: 'GPU load', unit: '%' },
    { name: 'audio.level', description: 'Sound: loudness of what the PC plays', unit: '' },
    { name: 'audio.band.3', description: 'Sound: band 4 of 16 (97 Hz to 144 Hz)', unit: '' },
  ],
  sensors: [
    { name: 'sensor:nvml/pci-0-27-0/temp', label: 'GPU core', kind: 'temperature', unit: '°C', hardware: 'NVIDIA GeForce RTX 3090', part: 'NVIDIA GeForce RTX 3090', part_key: 'gpu:0-27-0' },
    { name: 'sensor:nvml/pci-0-27-0/load', label: 'GPU core', kind: 'load', unit: '%', hardware: 'NVIDIA GeForce RTX 3090', part: 'NVIDIA GeForce RTX 3090', part_key: 'gpu:0-27-0' },
    { name: 'sensor:nvml/pci-0-27-0/fan1', label: 'Fan 1 speed', kind: 'load', unit: '%', hardware: 'NVIDIA GeForce RTX 3090', part: 'NVIDIA GeForce RTX 3090', part_key: 'gpu:0-27-0' },
    { name: 'sensor:system/mem/used', label: 'Physical memory used', kind: 'data', unit: 'GB', hardware: 'System memory', part: 'System memory', part_key: 'memory' },
    { name: 'sensor:lhm/x/a', label: 'GPU core', kind: 'clock', unit: 'MHz', hardware: 'Some box', part: 'Some box', part_key: 'src:x' },
    { name: 'sensor:lhm/x/b', label: 'GPU core', kind: 'power', unit: 'W', hardware: 'Some box', part: 'Some box', part_key: 'src:x' },
    { name: 'sensor:calc/1', label: 'Temperature', kind: 'temperature', unit: '°C', hardware: 'Calculated', part: 'Calculated', part_key: 'calculated' },
  ],
  signals: { 'cpu.temp': 50, 'gpu.temp': 40, 'gpu.load': 3, 'audio.level': 0, 'audio.band.3': 0, 'sensor:nvml/pci-0-27-0/temp': 40, 'sensor:lhm/x/a': 1, 'sensor:lhm/x/b': 2, 'sensor:calc/1': 4, 'sensor:system/mem/used': 5 },
};
const names = (/** @type {any[]} */ devices) => devices.map((d) => [d.name, [...d.main, ...d.more, ...d.detail].map((x) => [x.value, x.name])]);

test('the names of sensors: fixed ones, and those with a number or a part in them', () => {
  assert.equal(sensorName('Fan 2 duty'), 'Fan 2 duty', 'English as the service says it');
  german();
  assert.equal(sensorName('Average core clock'), 'Mittlerer Kerntakt');
  assert.equal(sensorName('Fan 2 duty'), 'Lüfter 2: Ansteuerung');
  assert.equal(sensorName('12V pin 3 current'), '12-V-Pin 3: Strom');
  assert.equal(sensorName('12V pin 1–6 current'), '12-V-Pin 1–6: Strom', 'the Monitor page’s row of alike readings');
  assert.equal(sensorName('C: used'), 'C: belegt');
  assert.equal(sensorName('Fan 2 (4-pin)'), 'Lüfter 2 (4-polig)');
  assert.equal(sensorName('3.3 V rail voltage'), '3,3-V-Schiene: Spannung', 'a rail’s volts with the language’s decimal sign');
  assert.equal(sensorName('-12 V rail current'), '-12-V-Schiene: Strom');
  assert.equal(sensorName('12 V channel 3 current'), '12-V-Kanal 3: Strom');
  assert.equal(sensorName('3.3 V rail ripple'), '3.3 V rail ripple', 'one no message says stays as the service says it');
  setLanguage('fr', { ...frShell, ...frReadings });
  assert.equal(sensorName('Pin 1 voltage'), 'Broche 1\u00a0: tension');
  assert.equal(sensorName('3.3 V rail power'), 'Rail 3,3 V\u00a0: puissance');
  setLanguage('en');
});

test('a name that isn’t known stays as it is: another program’s, a chip’s, the user’s', () => {
  german();
  for (const x of ['CPU Package Power', 'Tctl', 'CPU #3', 'Fan Xpert', 'Total Board Power (TBP)', '']) assert.equal(sensorName(x), x);
  assert.equal(sensorNameOf('sensor:calc/1', 'Temperature'), 'Temperature', 'the user named it');
  assert.equal(sensorNameOf('calc/1', 'Temperature'), 'Temperature');
  assert.equal(sensorNameOf('drive/x/temp', 'Temperature'), 'Temperatur');
  assert.equal(channelName({ label: 'Fan 1', name: 'Port 1', channel: 'p1' }), 'Fan 1', 'the user’s name');
  assert.equal(channelName({ name: 'Port 1', channel: 'p1' }), 'Anschluss 1');
  setLanguage('en');
});

test('values, the display’s metrics, parts and what a curve follows', () => {
  german();
  assert.equal(valueName('CPU load, all cores'), 'CPU-Auslastung, alle Kerne');
  assert.equal(valueName('Engine RPM'), 'Motordrehzahl');
  assert.equal(valueName('Sound: band 4 of 16 (97 Hz to 144 Hz)'), 'Ton: Band 4 von 16 (97 Hz bis 144 Hz)');
  assert.equal(valueName('my own adapter’s value'), 'my own adapter’s value');
  assert.equal(metricName('1% low'), '1\u00a0% Low');
  assert.equal(partName('System memory'), 'Arbeitsspeicher');
  assert.equal(sourceName('Demo SSD · Temperature limit'), 'Demo SSD · Temperaturlimit');
  assert.equal(sourceName('GPU load'), 'GPU-Auslastung');
  setLanguage('en');
});

test('readings by device: the same readings in the same places whatever the language, with its names', () => {
  setLanguage('en');
  const en = names(readingDevices(SIGNALS, null));
  german();
  const de = names(readingDevices(SIGNALS, null));
  const ids = (/** @type {any} */ list) => list.map((/** @type {any} */ [, items]) => items.map((/** @type {any} */ x) => x[0]));
  assert.deepEqual(ids(de), ids(en));
  const all = Object.fromEntries(de.flatMap(([, items]) => /** @type {any} */ (items)));
  assert.equal(all['sensor:lhm/x/a'], 'GPU-Kern: Takt', 'two of one name: with what each measures');
  assert.equal(Object.fromEntries(en.flatMap(([, items]) => /** @type {any} */ (items)))['sensor:lhm/x/a'], 'GPU core clock');
  assert.equal(all['audio.level'], 'Lautheit');
  assert.equal(all['sensor:calc/1'], 'Temperature');
  assert.ok(de.some(([name]) => name === 'Arbeitsspeicher'));
  setLanguage('en');
});

test('a search finds a reading by its name in the language on show and by its English one', () => {
  german();
  const items = signalOptions(SIGNALS, null);
  const { all } = readingIndex(items);
  const found = (/** @type {string} */ q) => searchReadings(all, q).map((x) => x.value);
  assert.ok(found('lüfter 1').includes('sensor:nvml/pci-0-27-0/fan1'));
  assert.ok(found('fan 1 speed').includes('sensor:nvml/pci-0-27-0/fan1'));
  assert.ok(found('gpu-auslastung').includes('gpu.load'));
  assert.equal(signalTitle(items, 'sensor:nvml/pci-0-27-0/temp'), 'GPU-Kern (NVIDIA GeForce RTX 3090)');
  assert.equal(signalTitle(items, 'cpu.temp'), 'CPU-Temperatur (Tctl/Tdie oder Package)');
  setLanguage('en');
});

test('a WireView port left alone says so in the reader’s words, with its port', () => {
  german();
  assert.equal(missingText("COM5: Didn't answer three times; left alone. Set its port under Sensor sources, or plug it in again."),
    'COM5: Hat dreimal nicht geantwortet und wird in Ruhe gelassen. Lege seinen Anschluss unter Sensorquellen fest oder stecke es neu ein.');
  setLanguage('en');
});
