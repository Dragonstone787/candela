// Banners about the service on every page (shell/banners.js): fans at full
// speed because a part got too hot (the safety banner), a configuration Candela
// couldn't read in full when it started, a website address it couldn't listen on, settings it can't save, GPU values not
// applied at start after a crash, the emergency service not running, Candela not
// answering, and a browser on another computer that isn't paired yet, with the
// dialog that pairs it, and a browser on this PC that isn't signed in, with the
// page that says how to; and a restart for administrator rights that came back
// without them.

import { isObj } from './lib/util.js';
import { whenPairingNeeded, whenSignInNeeded } from './lib/api.js';
import { recoveryNotice } from './lib/service.js';
import { $, api, btn, busy, fill, h, on, storage, store } from './core.js';
import { openDialog } from './kit/dialog.js';
import { html, nothing } from './base/lit.js';
import { privateText } from './kit/secret.js';
import { setBanner } from './shell/banners.js';
import { t } from './shell/words.js';
import { watchAdminRestart } from './admin.js';

/** Shows the banners; call once, before the first request to the service. */
export function initNotices() {
  whenPairingNeeded(() => pairingNeeded());
  whenSignInNeeded(() => signInNeeded());
  watchAdminRestart();
  on('status', (s) => {
    const cfg = isObj(s?.config) ? s.config : null;
    if (!cfg) return;
    showRecovered(cfg.recovered);
    showSaveError(cfg.save_error);
    gpuSkipped = { reason: typeof s.gpu_start_skipped === 'string' ? s.gpu_start_skipped : null, run: String(s.instance ?? '') };
    showGpuSkipped();
    showGuardDown(isObj(s.emergency_service) ? s.emergency_service : null, String(s.instance ?? ''));
    showListening(isObj(s.listening) ? s.listening : null);
  });
  // A save that failed, or works again, is told at once over the live connection.
  on('live-config', (m) => showSaveError(m?.save_error));
  // The live status carries every fan channel's state once a second.
  on('fans-live', showOverheat);
  on('fans', showOverheat);
  on('route', () => { hotKey = null; showOverheat(); showGpuSkipped(); });
  // The live connection lost the service (and the status isn't answered either),
  // for longer than a restart takes: Candela isn't answering.
  // Each try to connect again that fails says "offline" again: the wait runs once.
  on('ws', (state) => {
    if (state !== 'offline') {
      clearTimeout(offlineTimer);
      offlineTimer = 0;
      setBanner('offline', null);
    } else if (!offlineTimer) {
      offlineTimer = window.setTimeout(() => setBanner('offline', { tone: 'warn', heading: t('offline.heading'), text: t('offline.text') }), OFFLINE_AFTER);
    }
  });
}

/** How long the service may not answer before the banner says so (a restart, an update). */
const OFFLINE_AFTER = 3000;
let offlineTimer = 0;

/* ─── Overheating: the fan safety runs the fans at full speed ─── */

let hotKey = null;

/**
 * While the fan safety acts (channels in state `critical`), every page says so in
 * the safety banner, with the reason when the fan data has it (the Cooling page
 * keeps it fresh).
 */
function showOverheat() {
  const hot = [...store.fanLive.values()].some((e) => e.state === 'critical');
  const safety = isObj(store.fans?.safety) ? store.fans.safety : null;
  const reason = hot && safety?.active && typeof safety.reason === 'string' ? safety.reason : '';
  const onCooling = location.hash.startsWith('#/cooling');
  const key = hot ? JSON.stringify([reason, onCooling]) : null;
  if (key === hotKey) return;
  hotKey = key;
  setBanner('hot', hot ? {
    tone: 'safety',
    heading: reason ? t('hot.headingWhy', { reason }) : t('hot.heading'),
    text: html`${t('hot.text')}${onCooling ? nothing : html` <a href="#/cooling">${t('page.cooling')}</a>`}`,
  } : null);
}

/* ─── The configuration recovered at start ─── */

const DISMISSED = 'config.recovery.dismissed';
let recoveredKey = null;

/** The banner for `status.config.recovered`: until dismissed in this browser. */
function showRecovered(recovered) {
  const n = recoveryNotice(recovered);
  const key = n ? n.key : null;
  if (key === recoveredKey) return;
  recoveredKey = key;
  if (!n || storage.get(DISMISSED, null) === n.key) { setBanner('recovered', null); return; }
  setBanner('recovered', {
    tone: 'warn',
    heading: n.title,
    text: html`${n.problems.length ? html`<ul class="shell-banner-list">${n.problems.map((p) => html`<li>${privateText(p)}</li>`)}</ul>` : nothing}${privateText(n.lines.join(' '))}`,
    dismissible: true,
    onDismiss: () => storage.set(DISMISSED, n.key),
  });
}

/* ─── The saved website address couldn't be had at the start ─── */

let listeningKey = null;

/**
 * Candela listens on this PC only, as the saved website address couldn't be had at
 * this start (`status.listening`): for as long as this run lasts.
 * @param {{ wanted?: string, on?: string } | null} l
 */
function showListening(l) {
  const key = l ? JSON.stringify([l.wanted, l.on]) : null;
  if (key === listeningKey) return;
  listeningKey = key;
  setBanner('listening', l ? {
    tone: 'warn',
    heading: t('listen.heading'),
    text: html`${t('listen.text', { wanted: String(l.wanted ?? '') })} <a href="#/settings/connections/bind">${t('listen.link')}</a>`,
  } : null);
}

/* ─── GPU values not applied at start ─── */

const GPU_DISMISSED = 'gpu.start-skipped.dismissed';
/** @type {{ reason: string | null, run: string }} */
let gpuSkipped = { reason: null, run: '' };
let gpuKey = null;

/**
 * "Apply at start" didn't apply the GPU values because the PC went down while they
 * were on the card (`status.gpu_start_skipped`): until dismissed for this run of
 * the service. Not on the Performance page, whose GPU tab says it itself.
 */
function showGpuSkipped() {
  const { reason, run } = gpuSkipped;
  const onGpu = location.hash.startsWith('#/performance');
  const show = !!reason && !onGpu && storage.get(GPU_DISMISSED, null) !== run;
  const key = show ? JSON.stringify([reason, run]) : null;
  if (key === gpuKey) return;
  gpuKey = key;
  if (!show || !reason) { setBanner('gpu', null); return; }
  setBanner('gpu', {
    tone: 'warn',
    heading: t('gpu.heading'),
    text: html`${reason.charAt(0).toUpperCase()}${reason.slice(1)}. <a href="#/performance">${t('page.performance')}</a>`,
    dismissible: true,
    onDismiss: () => { storage.set(GPU_DISMISSED, run); gpuKey = null; },
  });
}

/* ─── The emergency service isn't running ─── */

const GUARD_DISMISSED = 'guard.down.dismissed';
let guardKey = null;

/**
 * Candela's emergency service doesn't run (`status.emergency_service`): it ended
 * too often within an hour, or can't be started; or it runs, but the fans and pumps on
 * USB that fan control took over can't be recorded for it (`records`). Until that is
 * over, or the banner is dismissed for this run of the service and this reason.
 * @param {{ why?: string, again_in_s?: number, starts?: number, error?: string } | null} down
 * @param {string} run
 */
function showGuardDown(down, run) {
  const why = down?.why === 'too_often' || down?.why === 'failed' || down?.why === 'records' ? down.why : null;
  const minutes = why === 'too_often' ? Math.max(1, Math.ceil(Number(down?.again_in_s ?? 0) / 60)) : 0;
  const error = why !== 'too_often' && typeof down?.error === 'string' ? down.error : '';
  const dismissed = JSON.stringify([why, run]);
  const show = !!why && storage.get(GUARD_DISMISSED, null) !== dismissed;
  const key = show ? JSON.stringify([why, minutes, error, run]) : null;
  if (key === guardKey) return;
  guardKey = key;
  if (!show) { setBanner('guard', null); return; }
  setBanner('guard', {
    tone: 'warn',
    heading: why === 'records' ? t('guard.recordsHeading') : t('guard.heading'),
    text: why === 'too_often'
      ? t('guard.tooOften', { starts: Number(down?.starts ?? 5), minutes })
      : why === 'records' ? t('guard.records', { error }) : t('guard.failed', { error }),
    dismissible: true,
    onDismiss: () => { storage.set(GUARD_DISMISSED, dismissed); guardKey = null; },
  });
}

/* ─── Settings that can't be saved ─── */

let saveError = null;

/** The warning while saving the configuration fails; gone once a save works. */
function showSaveError(err) {
  const text = typeof err === 'string' && err ? err : null;
  if (text === saveError) return;
  saveError = text;
  setBanner('saving', text ? {
    tone: 'bad',
    heading: t('saving.heading', { error: text }),
    text: t('saving.text'),
  } : null);
}

/* ─── Pairing a browser on another computer ─── */

const pairing = { dialog: null, declined: false };

/** A request was refused because this browser isn't paired: ask for the code once. */
function pairingNeeded() {
  const boot = $('#boot');
  if (boot) fill(boot, h('span', { class: 'boot-dot' }), t('pair.boot'));
  if (pairing.declined) showNotPaired();
  else askToPair();
}

/** After "Not now": the banner offers pairing again, instead of a dialog every few seconds. */
let notPairedShown = false;
function showNotPaired() {
  if (notPairedShown) return;
  notPairedShown = true;
  setBanner('pairing', {
    tone: 'warn',
    heading: t('pair.heading'),
    text: t('pair.text'),
    actions: html`<button type="button" class="btn sm primary" @click=${() => {
      pairing.declined = false;
      notPairedShown = false;
      setBanner('pairing', null);
      askToPair();
    }}>${t('pair.title')}</button>`,
  });
}

/**
 * The dialog that pairs this browser: the code shown in Settings on the PC Candela
 * runs on goes to `POST /api/pair`, which answers with the cookie that pairs it;
 * then the page loads again.
 */
function askToPair() {
  if (pairing.dialog) return;
  const input = h('input', {
    type: 'text', class: 'pair-code', name: 'pairing-code', autocomplete: 'off', spellcheck: 'false',
    autocapitalize: 'characters', maxlength: 64, placeholder: 'XXXX-XXXX-XXXX-XXXX-XXXX',
  });
  const err = h('p', { class: 'field-error', role: 'alert', hidden: true });
  const pairBtn = btn(t('pair.pair'), null, { primary: true, type: 'submit' });
  let paired = false;
  input.autofocus = true;
  const dlg = openDialog({
    heading: t('pair.title'),
    body: h('div', { class: 'stack' },
      h('p', { class: 'dlg-text' }, t('pair.intro')),
      h('label', { class: 'field' }, h('span', {}, t('pair.code')), input),
      err),
    footer: [btn(t('pair.notNow'), () => dlg.close()), pairBtn],
    submit: () => send(),
    onClose: () => {
      pairing.dialog = null;
      if (paired) return;
      pairing.declined = true;
      showNotPaired();
    },
  });
  pairing.dialog = dlg;

  async function send() {
    const code = input.value.trim();
    if (!code) { input.focus(); return; }
    await busy(pairBtn, async () => {
      try {
        await api.post('/api/pair', { code });
        paired = true;
        location.reload();
      } catch (e) {
        err.hidden = false;
        err.textContent = e.status === 401 ? t('pair.wrong') : e.message;
        input.select();
        input.focus();
      }
    }, t('pair.pairing'));
  }
}

/* ─── Signing in a browser on this PC ─── */

/** The page shown while this browser isn't signed in, once shown. @type {HTMLElement | null} */
let signInPage = null;

/**
 * A request was refused because this browser on the PC Candela runs on isn't
 * signed in (it has no cookie, or one of an old token): one page instead of
 * broken ones, saying how to sign in. It goes away by itself (the page loads
 * again) once this browser is signed in, for example by `candela open` opening
 * Candela in it.
 */
function signInNeeded() {
  const boot = $('#boot');
  if (boot) fill(boot, h('span', { class: 'boot-dot' }), t('local.boot'));
  if (signInPage) return;
  signInPage = h('div', { class: 'signin-page', role: 'alert' },
    h('div', { class: 'signin-box' },
      h('h1', {}, t('local.heading')),
      h('p', {}, t('local.text')),
      h('p', { class: 'signin-how' }, t('local.how'))));
  document.body.append(signInPage);
  const look = async () => {
    try {
      const res = await fetch('/api/status', { cache: 'no-store' });
      const s = res.ok ? await res.json() : null;
      if (isObj(s) && s.signed_in !== false) { location.reload(); return; }
    } catch { /* not answering now: look again */ }
    setTimeout(look, 3000);
  };
  setTimeout(look, 3000);
}
