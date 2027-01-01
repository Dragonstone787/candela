// @ts-check
// The PawnIO notice of the Devices, Fan control and AIO pages: says that PawnIO
// must be installed when this PC's hardware needs it (a cooler with a pump,
// whose curves follow the CPU temperature, or RAM lighting over the SMBus), and
// installs it the way Settings › This PC does (PawnIO's own installer, checked by
// the service, or winget). Shown only on Windows, only on the PC Candela runs
// on, only while PawnIO is missing (`GET /api/system/pawnio`).
//
//   page.append(pawnioNotice(signal, { only: 'aio' }));
//
// The notice is <cd-pawnio-notice>, empty and hidden until the service says it
// is needed; it asks again every 1.5 s while PawnIO installs. Devices and Fan
// control load this module when they open, and PawnIO is rarely missing, so what
// the notice shows itself with loads only once it has something to say.

import { CdElement } from './base/element.js';
import { html, nothing } from './base/lit.js';
import { api, apiMaybe, LONG_TIMEOUT } from './lib/api.js';
import { installDialog, startedText } from './lib/installs.js';
import { systemSaid } from './lib/system-words.js';
import { loadArea } from './language.js';
import { loadDevices } from './core.js';
import { onThisPc, refreshStatus } from './shell.js';
import { toast } from './kit/toast.js';
import './kit/button.js';
import { messages } from './lib/i18n.js';

const t = messages('shell.pawnio', {
  heading: 'PawnIO needs to be installed',
  install: 'Install PawnIO',
  starting: 'Starting…',
  installed: 'PawnIO is installed',
  usesIt: 'Candela uses it right away.',
  couldnt: 'Couldn’t install PawnIO: {why}',
  where: 'Components',
});

/** @typedef {{ what?: string, text?: string }} Reason */

/**
 * The install's progress, the dialog and the note: loaded once, the first time a
 * notice is needed (a failed load is tried again next time).
 * @typedef {{ installJob: typeof import('./install-job.js').installJob, confirmDialog: typeof import('./kit/dialog.js').confirmDialog }} Parts
 * @type {Promise<Parts> | null}
 */
let parts = null;
/** @returns {Promise<Parts>} */
function loadParts() {
  parts ||= Promise.all([import('./install-job.js'), import('./kit/dialog.js'), import('./kit/display.js'), loadArea('system')])
    .then(([job, dialog]) => ({ installJob: job.installJob, confirmDialog: dialog.confirmDialog }))
    .catch((e) => {
      parts = null;
      throw e;
    });
  return parts;
}

/** A maker's page opens in a tab of its own; the website stays. @param {Event} e @param {string} url */
function openOutside(e, url) {
  e.preventDefault();
  window.open(url, '_blank', 'noopener,noreferrer');
}

export class CdPawnioNotice extends CdElement {
  static properties = {
    only: {},
    data: { state: true },
  };

  #timer = 0;
  #wasRunning = false;
  /** What it shows itself with (loadParts), once it has something to say. @type {Parts | null} */
  #parts = null;

  constructor() {
    super();
    /** Only for this kind of hardware: "aio" or "ram"; every kind without. */
    this.only = '';
    /** GET /api/system/pawnio. @type {any} */
    this.data = null;
  }

  connectedCallback() {
    super.connectedCallback();
    this.classList.add('pawnio-need');
    this.setAttribute('role', 'region');
    this.setAttribute('aria-label', 'PawnIO');
    this.life.addEventListener('abort', () => clearTimeout(this.#timer), { once: true });
    this.#load();
  }

  async #load() {
    clearTimeout(this.#timer);
    if (this.life.aborted || !onThisPc()) return;
    // While an install runs, a question that fails (the service restarting) asks again.
    const retry = () => { if (this.#wasRunning && !this.life.aborted) this.#timer = window.setTimeout(() => this.#load(), 1500); };
    let n;
    try { n = await apiMaybe('/api/system/pawnio'); } catch { retry(); return; }
    if (this.life.aborted) return;
    if (!this.#parts && n?.dependency && this.#reasons(n).length) {
      try { this.#parts = await loadParts(); } catch { retry(); return; }
      if (this.life.aborted) return;
    }
    const job = n?.dependency?.job;
    const running = job?.state === 'running';
    if (this.#wasRunning && !running) {
      toast(systemSaid(job?.message || '') || t('installed'), { kind: job?.state === 'failed' ? 'error' : 'ok', timeout: 8000 });
      refreshStatus().catch(() => {});
      loadDevices(true).catch(() => {});
    }
    this.#wasRunning = running;
    this.data = n;
    if (running) this.#timer = window.setTimeout(() => this.#load(), 1500);
  }

  /** @param {any} dep @param {Event} e */
  async #install(dep, e) {
    // The element the listener is on (the click's target is the button inside it);
    // read now, as the event forgets it once its dispatch ends.
    const button = /** @type {any} */ (e.currentTarget);
    const dialog = installDialog(dep);
    const { confirmDialog } = await loadParts();
    const ok = await confirmDialog({ heading: dialog.title, message: `${dialog.message} ${t('usesIt')}`, confirm: dialog.confirm, danger: false });
    if (!ok) return;
    await button.run(async () => {
      try {
        await api.post('/api/system/install', { id: 'pawnio' }, { timeout: LONG_TIMEOUT });
        toast(startedText(dep), { kind: 'info', timeout: 6000 });
        this.#wasRunning = true;
      } catch (err) {
        toast(t('couldnt', { why: /** @type {Error} */ (err).message }), { kind: 'error' });
      }
    });
    this.#load();
  }

  /** The notice shows only when there is something to say. */
  willUpdate() {
    this.hidden = !this.#parts || !this.#reasons().length || !this.data?.dependency;
  }

  /** Why PawnIO is needed, for this notice's kind of hardware. @param {any} [n] GET /api/system/pawnio */
  #reasons(n = this.data) {
    if (!n?.show) return [];
    return (/** @type {Reason[]} */ (Array.isArray(n.reasons) ? n.reasons : [])).filter((r) => !this.only || r.what === this.only);
  }

  render() {
    const reasons = this.#reasons();
    const dep = this.data?.dependency;
    const parts = this.#parts;
    if (!parts || !reasons.length || !dep) return nothing;
    const running = dep.job?.state === 'running';
    return html`<cd-note tone="warn" heading=${t('heading')}>
      ${reasons.map((r) => html`<p>${systemSaid(r.text)}</p>`)}
      ${!running && !dep.install && dep.fix ? html`<p class="pawnio-fix">${systemSaid(dep.fix)}</p>` : nothing}
      ${parts.installJob(dep)}
      <div class="pawnio-actions">
        ${!running && dep.install ? html`<cd-button small primary icon="download" label=${t('install')} busy-label=${t('starting')}
          @click=${(/** @type {Event} */ e) => this.#install(dep, e)}></cd-button>` : nothing}
        ${running ? nothing : (Array.isArray(dep.links) ? dep.links : []).map((/** @type {any} */ l) => html`<cd-button small ?ghost=${!!dep.install} icon="external"
          label=${l.label} href=${l.url} @click=${(/** @type {Event} */ e) => openOutside(e, l.url)}></cd-button>`)}
        <cd-button small ghost label=${t('where')} href="#/settings/pc/dependencies"></cd-button>
      </div>
    </cd-note>`;
  }
}
customElements.define('cd-pawnio-notice', CdPawnioNotice);

/**
 * The notice, empty and hidden until the service says it is needed.
 * @param {AbortSignal} signal  The page's: the notice goes with it.
 * @param {{ only?: 'aio' | 'ram' }} [opts]  Only for this kind of hardware.
 * @returns {HTMLElement}
 */
export function pawnioNotice(signal, { only } = {}) {
  const el = /** @type {CdPawnioNotice} */ (document.createElement('cd-pawnio-notice'));
  if (only) el.only = only;
  el.hidden = true;
  signal.addEventListener('abort', () => el.remove(), { once: true });
  return el;
}
