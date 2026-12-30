// @ts-check
// Settings › Expert: the problem report and the log, Candela's files and its own speed.

import { html, nothing } from '../../base/lit.js';
import { messages } from '../../lib/i18n.js';
import { boardCard, groupApply } from './board.js';
import {
  adaptersDir, diagnosticsSheet, fileRows, lastLine, logRows, logSheet, otherKeys, otherRows, recentLog, speedRows, threads, watchEngine,
} from './developer.js';
import { showRateRow } from './devices.js';
import { allSections, report, reportHeading, reportRow, reportSheet } from './report.js';
import { gpuSwitchRow } from './system.js';

const t = messages('settings.tab-expert', {
  log: 'Log',
  files: 'Files',
  speed: 'Speed',
  other: 'From a newer service',
  recent: 'Recent log',
  diagnostics: 'Diagnostics',
});

/** @type {import('../settings.js').Tab} */
export const tab = {
  uses: [lastLine, threads, adaptersDir],
  board: () => html`
    ${boardCard(t('log'), html`${reportRow()}${logRows()}`)}
    ${boardCard(t('files'), html`${fileRows()}${gpuSwitchRow()}`, { actions: groupApply('games') })}
    ${boardCard(t('speed'), html`${speedRows()}${showRateRow()}`)}
    ${otherKeys().length ? boardCard(t('other'), otherRows()) : nothing}`,
  sheets: {
    'problem-report': { heading: reportHeading, body: reportSheet, uses: [report], closed: allSections, wide: true },
    'recent-log': { heading: () => t('recent'), body: logSheet, uses: [recentLog], wide: true },
    diagnostics: { heading: () => t('diagnostics'), body: diagnosticsSheet, uses: [threads.live], opened: watchEngine },
  },
};
