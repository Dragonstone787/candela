// @ts-check
// Settings › This PC: the drivers and programs Candela uses here, where the
// readings come from, what the lights get and when, and screen capture.

import { html } from '../../base/lit.js';
import { messages } from '../../lib/i18n.js';
import { captureRows, screens } from './ambience.js';
import { boardCard, groupApply } from './board.js';
import { deviceList, driverRows, holdRow } from './devices.js';
import { fpsRow } from './general.js';
import { fadeRow, idle, idleRows } from './lighting.js';
import { sourceRows } from './sensors.js';
import { componentsSheet, needsRows, programsSheet, system } from './system.js';

const t = messages('settings.tab-pc', {
  drivers: 'Drivers and programs',
  sources: 'Sensor sources',
  output: 'Light output',
  capture: 'Screen capture',
  components: 'Components',
  programs: 'Other lighting programs',
});

/** @type {import('../settings.js').Tab} */
export const tab = {
  uses: [system.live, deviceList, idle, screens],
  board: () => html`
    ${boardCard(t('drivers'), html`${driverRows()}${needsRows()}`)}
    ${boardCard(t('sources'), sourceRows(), { id: 'setting-sensor-sources', actions: groupApply('sensors') })}
    ${boardCard(t('output'), html`${fpsRow()}${fadeRow()}${holdRow()}${idleRows()}`)}
    ${boardCard(t('capture'), captureRows())}`,
  sheets: {
    dependencies: { heading: () => t('components'), body: componentsSheet },
    programs: { heading: () => t('programs'), body: programsSheet },
  },
};
