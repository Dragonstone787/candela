// The alerts on every page (banners, shell/banners.js): the countdown to a
// shutdown or sleep with the button that cancels it, and the alerts on now that
// notify, until dismissed; and how many alerts are on (Monitor's count in the
// navigation). It follows `alerts` of `GET /api/status` and of the live status
// message (once a second).

import { isObj } from './lib/util.js';
import { countdownText, noticeAlerts } from './lib/alerts.js';
import { api, busy, h, on, reportError, toast } from './core.js';
import { html, nothing } from './base/lit.js';
import { setBanner } from './shell/banners.js';
import { alertsOn } from './shell/state.js';
import { messages } from './lib/i18n.js';

// The alerts' words (lib/i18n.js). This module loads before any translation:
// t() is called only as the banners show.
const t = messages('shell.alerts', {
  alerts: 'Alerts',
  // {time} is the countdown, which counts down in place.
  'shutdown.heading': 'The PC shuts down in {time}: {name}.',
  'suspend.heading': 'The PC goes to sleep in {time}: {name}.',
  'shutdown.cancel': 'Cancel the shutdown',
  'suspend.cancel': 'Cancel the sleep',
  'shutdown.cancelled': 'The shutdown is cancelled. The PC stays on while “{name}” lasts.',
  'suspend.cancelled': 'The sleep is cancelled. The PC stays on while “{name}” lasts.',
  'shutdown.cancelFailed': 'Couldn’t cancel the shutdown',
  'suspend.cancelFailed': 'Couldn’t cancel the sleep',
  noCountdown: 'No countdown runs now.',
  saveWork: 'Save your work, or cancel it to keep the PC on while this alert lasts.',
  alert: 'Alert: {name}.',
  alertsOn: { one: '{n} alert is on.', other: '{n} alerts are on.' },
  onNow: 'It is on now.',
});

/** The last `alerts` the service sent. @type {any} */
let live = null;
/** When the countdown runs out (Date.now() time); 0: none runs. */
let deadline = 0;
/** Alerts dismissed while on: they show again once they end and start again. */
const dismissed = new Set();
let shownKey = '';
/** The countdown's time on show, updated in place. @type {HTMLElement | null} */
let timeEl = null;
let ticker = 0;

/** Starts showing the alerts; call once. */
export function initAlertNotice() {
  on('status', (s) => take(s?.alerts));
  on('status-live', (m) => take(m?.alerts));
  on('route', () => show());
}

/** Takes `alerts` from the service (older services send none: nothing shows). */
function take(alerts) {
  if (!isObj(alerts)) return;
  live = alerts;
  const c = isObj(alerts.countdown) ? alerts.countdown : null;
  deadline = c ? Date.now() + Math.max(0, Number(c.left_s) || 0) * 1000 : 0;
  const onNow = new Set((Array.isArray(alerts.active) ? alerts.active : []).map((a) => a?.id));
  alertsOn.value = [...onNow].filter((id) => id !== undefined).length;
  for (const id of [...dismissed]) if (!onNow.has(id)) dismissed.delete(id);
  show();
}

const secondsLeft = () => Math.max(0, (deadline - Date.now()) / 1000);

function show() {
  const c = isObj(live?.countdown) ? live.countdown : null;
  // The alert counting down shows in the countdown only.
  const list = noticeAlerts(live, dismissed).filter((a) => a.id !== c?.id);
  const onAlerts = location.hash.startsWith('#/monitor/alerts');
  const key = JSON.stringify([c && [c.id, c.action], list.map((a) => [a.id, a.text]), onAlerts]);
  if (key !== shownKey) {
    shownKey = key;
    timeEl = null;
    setBanner('countdown', c ? countdownBanner(c, onAlerts) : null);
    setBanner('alerts', list.length ? alertsBanner(list, onAlerts) : null);
  }
  clearInterval(ticker);
  ticker = 0;
  if (c && timeEl) {
    tick();
    ticker = window.setInterval(tick, 250);
  }
}

function tick() {
  if (timeEl) timeEl.textContent = countdownText(secondsLeft());
}

/** `text` ending as a sentence ends (it may say what to do already). @param {string} text */
const sentence = (text) => (/[.!?]$/.test(text) ? text : `${text}.`);

/** The link to Monitor › Alerts, unless that is on show. @param {boolean} onAlerts */
const alertsLink = (onAlerts) => (onAlerts ? nothing : html` <a href="#/monitor/alerts">${t('alerts')}</a>`);

/**
 * The countdown: what happens in how long, why, and the button that cancels it.
 * @returns {import('./shell/banners.js').Banner}
 */
function countdownBanner(c, onAlerts) {
  const alert = (Array.isArray(live?.active) ? live.active : []).find((a) => a?.id === c.id);
  timeEl = h('span', { class: 'alert-count tnum', role: 'timer', 'aria-live': 'off' }, countdownText(secondsLeft()));
  const what = c.action === 'suspend' ? 'suspend' : 'shutdown';
  /** @param {Event} e */
  const cancel = (e) => busy(/** @type {HTMLButtonElement} */ (e.currentTarget), async () => {
    try {
      const r = await api.post('/api/alerts/cancel');
      toast(r?.cancelled ? t(`${what}.cancelled`, { name: c.name }) : t('noCountdown'), { kind: 'ok', timeout: 5000 });
      if (isObj(r?.live)) take(r.live);
    } catch (err) { reportError(err, t(`${what}.cancelFailed`)); }
  });
  const [before, after = ''] = t(`${what}.heading`, { name: c.name }).split('{time}');
  return {
    key: 'countdown',
    tone: 'bad',
    heading: html`${before}${timeEl}${after}`,
    text: html`${alert?.text ? `${sentence(alert.text)} ` : ''}${t('saveWork')}${alertsLink(onAlerts)}`,
    actions: html`<button type="button" class="btn sm primary danger" @click=${cancel}>${t(`${what}.cancel`)}</button>`,
  };
}

/**
 * The alerts on now that notify, until dismissed (they show again once they
 * end and start again).
 * @returns {import('./shell/banners.js').Banner}
 */
function alertsBanner(list, onAlerts) {
  return {
    key: 'alerts',
    tone: 'warn',
    heading: list.length === 1 ? t('alert', { name: list[0].name }) : t('alertsOn', { n: list.length }),
    text: list.length === 1
      ? html`${list[0].text ? `${list[0].text}.` : t('onNow')}${alertsLink(onAlerts)}`
      : html`<ul class="shell-banner-list">${list.map((a) => html`<li><b>${a.name}</b>${a.text ? `: ${a.text}` : ''}</li>`)}</ul>${alertsLink(onAlerts)}`,
    dismissible: true,
    onDismiss: () => {
      for (const a of list) dismissed.add(a.id);
      shownKey = '';
      show();
    },
  };
}
