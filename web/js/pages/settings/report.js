// @ts-check
// Settings › Expert › Problem report: one text for an issue, shown section by
// section before it is saved or copied, each section with a tick (`GET
// /api/report`: this PC's only). The service leaves out what is private; Candela
// sends the text nowhere.

import { html, nothing, signal } from '../../base/lit.js';
import { api, LONG_TIMEOUT } from '../../lib/api.js';
import { messages } from '../../lib/i18n.js';
import '../../kit/button.js';
import '../../kit/checkbox.js';
import '../../kit/display.js';
import { opener, row, val } from './board.js';
import { copy } from './parts.js';
import { Source } from './source.js';
import { here } from './store.js';

const t = messages('settings.report', {
  report: 'Problem report',
  reportText: 'A text for an issue: versions, modules, devices with their errors, settings and the log, without passwords, addresses, serial numbers and names. You read it first; Candela sends it nowhere.',
  open: 'Versions, devices, settings, log',
  thisPcOnly: 'Only on the PC Candela runs on',
  making: 'Collecting…',
  older: 'This service version can’t make a report.',
  couldnt: 'Couldn’t make the report: {why}',
  save: 'Save',
  copy: 'Copy',
  copied: 'Report copied',
  refresh: 'Refresh',
  versions: 'Versions',
  modules: 'Modules',
  devices: 'Devices',
  settings: 'Settings',
  log: 'Log',
  threads: 'Threads',
});

/** The sections this website has a name for; another goes by the service's. */
const TITLES = /** @type {Record<string, () => string>} */ ({
  versions: () => t('versions'), modules: () => t('modules'), devices: () => t('devices'), settings: () => t('settings'), log: () => t('log'), threads: () => t('threads'),
});

/** @typedef {{ name: string, head: string, sections: { id: string, title: string, text: string }[] }} Report */

/** The report, made when the sheet opens. @type {Source<Report>} */
export const report = new Source(async () => {
  const r = await api.get('/api/report', { timeout: LONG_TIMEOUT });
  return { name: String(r?.name || 'candela-report.txt'), head: String(r?.head ?? ''), sections: Array.isArray(r?.sections) ? r.sections : [] };
}, { when: here });

/** The sections left out, by id. @type {import('../../base/lit.js').Signal<readonly string[]>} */
const leftOut = signal(/** @type {readonly string[]} */ ([]));

/** The sheet closed: the next report has every section again. */
export const allSections = () => { leftOut.value = []; };

/** The file's text: its first lines and the ticked sections. @param {Report} r */
const textOf = (r) => [r.head, ...r.sections.filter((s) => !leftOut.value.includes(s.id)).map((s) => s.text)].join('\n');

/** Saves the text as a file the browser downloads. @param {Report} r */
function save(r) {
  const url = URL.createObjectURL(new Blob([textOf(r)], { type: 'text/plain;charset=utf-8' }));
  const a = document.createElement('a');
  a.href = url;
  a.download = r.name;
  a.hidden = true;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 10000);
}

/** The row in the Log card. */
export const reportRow = () => row({
  id: 'problem-report', heading: t('report'), help: t('reportText'),
  content: here() ? opener('#/settings/expert/problem-report', t('report'), t('open')) : val(t('thisPcOnly'), { dim: true }),
});

/** The sheet's heading. */
export const reportHeading = () => t('report');

/** The sheet: the sections with their ticks and texts. */
export function reportSheet() {
  if (!here()) return html`<p class="settings-muted">${t('thisPcOnly')}</p>`;
  const r = report.value;
  const failed = report.failed.value;
  const none = !r || r.sections.every((s) => leftOut.value.includes(s.id));
  return html`<div class="settings-line">
      <cd-button small primary icon="download" label=${t('save')} ?disabled=${none} @click=${() => r && save(r)}></cd-button>
      <cd-button small icon="copy" label=${t('copy')} ?disabled=${none} @click=${() => r && copy(textOf(r), t('copied'))}></cd-button>
      <cd-button small icon="refresh" label=${t('refresh')} @click=${(/** @type {Event} */ e) => /** @type {any} */ (e.currentTarget).run(() => report.refresh())}></cd-button></div>
    ${failed ? report.refused.value ? html`<cd-note live text=${failed}></cd-note>`
    : html`<cd-note tone="bad" live text=${failed === 'missing' ? t('older') : t('couldnt', { why: failed })}></cd-note>` : nothing}
    ${r ? r.sections.map(section) : failed ? nothing : html`<p class="settings-muted" role="status">${t('making')}</p>`}`;
}

/** @param {Report['sections'][number]} s */
function section(s) {
  const title = TITLES[s.id]?.() ?? s.title;
  const on = !leftOut.value.includes(s.id);
  // The title in the file's text says no more than the tick's.
  const text = s.text.replace(/^== .* ==\n/, '').trimEnd();
  return html`<section class="settings-report" data-report-section=${s.id}>
    <cd-checkbox label=${title} .checked=${on} @change=${(/** @type {Event} */ e) => {
      const ticked = /** @type {any} */ (e.currentTarget).checked;
      leftOut.value = ticked ? leftOut.value.filter((x) => x !== s.id) : [...leftOut.value, s.id];
    }}></cd-checkbox>
    ${on ? html`<pre class="settings-log" tabindex="0" aria-label=${title}>${text}</pre>` : nothing}
  </section>`;
}
