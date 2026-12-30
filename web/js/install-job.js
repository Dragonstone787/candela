// @ts-check
// An install's progress on Settings › This PC and in the PawnIO notice: its steps
// (download, check, the Windows prompt, install), a bar while it downloads, and
// the service's own sentence, which at the end says how it went and which way it
// took. The words and steps come from lib/installs.js; the steps and the bar are
// the kit's <cd-steps> and <cd-progress>.

import { html, nothing } from './base/lit.js';
import { jobProgress, jobSteps } from './lib/installs.js';
import { systemSaid } from './lib/system-words.js';
import './kit/steps.js';
import './kit/progress.js';
import { messages } from './lib/i18n.js';

const t = messages('shell.installJob', {
  steps: 'Install steps',
  download: 'Download',
});

/**
 * The job of dependency `d`, or nothing without one.
 * @param {{ install?: import('./lib/installs.js').Install | null, job?: import('./lib/installs.js').Job | null }} d
 */
export function installJob(d) {
  const job = d.job;
  if (!job) return nothing;
  const steps = jobSteps(d.install, job);
  const fraction = jobProgress(job);
  const tone = job.state === 'failed' ? 'bad' : job.state === 'done' ? 'ok' : '';
  return html`<div class="install-job">
    ${steps.length ? html`<cd-steps label=${t('steps')} .steps=${steps}></cd-steps>` : nothing}
    ${fraction !== null ? html`<cd-progress label=${t('download')} hide-label .value=${fraction}></cd-progress>` : nothing}
    <p class=${`install-message ${tone}`} role="status">${systemSaid(job.message || '')}</p>
  </div>`;
}
