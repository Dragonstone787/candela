// @ts-check
// Settings › General: the language and notifications, how Candela starts, the tray
// icon and the backups of the whole setup.

import { html, nothing } from '../../base/lit.js';
import { messages } from '../../lib/i18n.js';
import { backup, backups } from './backup.js';
import { boardCard } from './board.js';
import { alerts, keptNote, languageRow, notificationsRow } from './general.js';
import { startRows, system, tray, trayHere, trayRows, traySheet } from './system.js';
import { candelaRows } from './updates.js';

const t = messages('settings.tab-general', {
  start: 'Start-up',
  tray: 'Tray',
  backup: 'Backup',
  backups: 'Backups',
  import: 'Import a setup',
  trayValues: 'Tooltip values',
});

/** @type {import('../settings.js').Tab} */
export const tab = {
  uses: [alerts, system, tray, backups],
  notes: keptNote,
  board: () => html`
    ${boardCard('Candela', html`${languageRow()}${notificationsRow()}${candelaRows()}`)}
    ${boardCard(t('start'), startRows())}
    ${trayHere() ? boardCard(t('tray'), trayRows()) : nothing}
    ${boardCard(t('backup'), backup.rows(), { id: 'setting-backup' })}`,
  sheets: {
    'setup-backups': { heading: () => t('backups'), body: () => backup.backupsSheet(), closed: () => backup.closed() },
    'setup-review': { heading: () => t('import'), body: () => backup.importSheet(), closed: () => backup.closed(), row: 'setup-import' },
    'tray-values': { heading: () => t('trayValues'), body: traySheet, uses: [tray.live] },
  },
  left: () => backup.left(),
};
