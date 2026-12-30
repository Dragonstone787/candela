// @ts-check
// A pretend LibreHardwareMonitor for recording the demo's data: the web server that
// program offers (`/data.json`), with the demo's made-up PC (../pc.js) standing still
// at one moment. The service reads it like the real one, so the processor, the
// drives and so on in the recording are nobody's.

import { createServer } from 'node:http';
import { HARDWARE, RECORDED_AT, at } from '../pc.js';

/** What each kind of sensor is called in the tree, and its unit. @type {Record<string, [string, string]>} */
const GROUPS = {
  Voltage: ['Voltages', 'V'],
  Temperature: ['Temperatures', '°C'],
  Load: ['Load', '%'],
  Fan: ['Fans', 'RPM'],
  Control: ['Controls', '%'],
  Clock: ['Clocks', 'MHz'],
  Power: ['Powers', 'W'],
  Data: ['Data', 'GB'],
  Throughput: ['Throughput', 'MB/s'],
};

/** The tree as the program gives it: computer, hardware (and its chip), kinds, sensors. @param {number} [t] */
export function tree(t = RECORDED_AT) {
  const now = at(t);
  return {
    Text: 'Sensor',
    Children: [{
      Text: 'Demo PC',
      Children: HARDWARE.map((hw) => {
        const kinds = [...new Set(hw.sensors.map((x) => x.type))].map((type) => {
          const group = GROUPS[type];
          if (!group) throw new Error(`no group for sensors of the kind ${type}`);
          return {
            Text: group[0],
            Children: hw.sensors.filter((x) => x.type === type).map((x) => {
              const v = x.value(now);
              return { Text: x.name, Children: [], SensorId: x.id, Type: type, Value: `${v} ${group[1]}`, RawValue: v };
            }),
          };
        });
        return { Text: hw.name, Children: hw.chip ? [{ Text: hw.chip, Children: kinds }] : kinds };
      }),
    }],
  };
}

/** Serves the tree on this PC only, on a port of its own. @returns {Promise<{ url: string, close: () => void }>} */
export function serveLhm() {
  const body = JSON.stringify(tree());
  const server = createServer((req, res) => {
    res.writeHead(req.url === '/data.json' ? 200 : 404, { 'Content-Type': 'application/json' });
    res.end(req.url === '/data.json' ? body : '{}');
  });
  return new Promise((ok) => {
    server.listen(0, '127.0.0.1', () => {
      const { port } = /** @type {import('node:net').AddressInfo} */ (server.address());
      ok({ url: `http://127.0.0.1:${port}/data.json`, close: () => server.close() });
    });
  });
}
