// @ts-check
// Settings › Updates: Candela's version, the next one and the older ones, what
// happens on its own, the manufacturers' packages (../module-makers.js), and where
// updates come from; the devices' firmware too (../../firmware.js), never in a place
// of its own.

import { html, nothing, repeat } from '../../base/lit.js';
import { messages } from '../../lib/i18n.js';
import { boardCard } from './board.js';
import { automaticRows, updateSourceRows, updater, versionRows } from './updates.js';
import { versions, versionsRow, versionsSheet } from './update-versions.js';
import { firmware, firmwareRow, firmwareTitle, updatable } from '../../firmware.js';
import { addedMakers, makers, makersTitle, updateRow } from '../module-makers.js';

const t = messages('settings.tab-updates', {
  automatic: 'Automatic',
  source: 'Where updates come from',
  versions: 'Other versions',
});

/** @type {import('../settings.js').Tab} */
export const tab = {
  uses: [updater, makers, firmware],
  board: () => html`
    ${boardCard('Candela', html`${versionRows()}${versionsRow()}`)}
    ${boardCard(t('automatic'), automaticRows())}
    ${addedMakers().length ? boardCard(makersTitle(), html`${repeat(addedMakers(), (m) => m.id, updateRow)}`, { id: 'updates-makers' }) : nothing}
    ${updatable().length ? boardCard(firmwareTitle(), html`${repeat(updatable(), (d) => d.id, firmwareRow)}`, { id: 'updates-devices' }) : nothing}
    ${boardCard(t('source'), updateSourceRows())}`,
  sheets: {
    versions: { heading: () => t('versions'), body: versionsSheet, uses: [versions, updater] },
  },
};
