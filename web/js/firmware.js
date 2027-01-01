// @ts-check
// New firmware for the manufacturers' devices (`GET /api/firmware`,
// docs/develop/api/makers.md): their rows in Settings › Updates, and the banner on every
// page while a device is being updated, or an update was cut off.
//
// Candela only installs what the user asks for here, on the PC it runs on, and only where
// the device recovers from an update that was cut off. For the rest there is the
// manufacturer's own page.

import { icon } from './base/element.js';
import { effect, html, nothing } from './base/lit.js';
import { api, emit, loadDevices, reportError, storage } from './core.js';
import { onThisPc } from './shell.js';
import { isObj, num } from './lib/util.js';
import { sentenceCase } from './lib/format.js';
import { formatDate, messages } from './lib/i18n.js';
import { openReleaseNotes } from './updates.js';
import { Source } from './pages/settings/source.js';
import { setBanner } from './shell/banners.js';
import { confirmDialog } from './kit/dialog.js';
import { toast } from './kit/toast.js';
import './kit/button.js';
import './kit/display.js';
import './kit/menu.js';
import './kit/setting-row.js';

// (Of the shell: the banner shows on every page.)
const t = messages('shell.firmware', {
  title: 'Devices',
  ready: '{v} ready',
  upToDate: 'Up to date',
  security: 'Security',
  recommended: 'Recommended',
  withdrawn: 'The installed version was withdrawn: {why}',
  experimental: 'Nobody checked who made its package, so installing it needs experimental drivers.',
  experimentalLink: 'Turn on experimental drivers',
  from: 'Needs version {v} first.',
  install: 'Install',
  installOf: 'Install {v}',
  backTo: 'Go back to {v}',
  page: 'How to get it',
  news: 'What’s new',
  newsOf: '{name} {v}',
  later: 'Later',
  skip: 'Skip this version',
  offer: 'Offer it again',
  more: 'More for {name}',
  untilThen: 'Until {date}',
  skipped: 'Skipped',
  ask: 'Install firmware {v} on {name}?',
  askBack: 'Go back to firmware {v} on {name}?',
  askText: { one: 'Leave it plugged in and the PC on: it takes up to {n} minute, and its lighting stops meanwhile.', other: 'Leave it plugged in and the PC on: it takes up to {n} minutes, and its lighting stops meanwhile.' },
  onBattery: 'The PC runs on its battery ({percent} %): plug it in first if you can.',
  onBatteryNoCharge: 'The PC runs on its battery: plug it in first if you can.',
  running: '{name}: installing firmware {v}, {n} %',
  runningText: 'Leave it plugged in and the PC on.',
  restarting: '{name} restarts with firmware {v}',
  done: '{name} has firmware {v} now',
  failed: '{name}: firmware {v} isn’t installed',
  cutOff: 'The update of {name} was cut off',
  cutOffText: 'Plug it in and finish it: until then it may not work.',
  finish: 'Finish it',
  gone: 'I don’t have it any more',
  askGone: 'Forget the update of {name}?',
  askGoneText: 'Only if you don’t have the device any more, because you sent it back, say. Candela then stops asking for it and deletes the firmware file it kept to finish it.',
  forget: 'Forget it',
  couldntForget: 'Couldn’t forget it',
  couldntInstall: 'Couldn’t begin the update',
  couldntChoose: 'Couldn’t keep that',
});

const EVERY = 1000;
const DISMISSED = 'firmware.notice.dismissed';

/** `GET /api/firmware`; a service without it gives nothing. Asked again while an update runs. */
export const firmware = new Source(() => api.get('/api/firmware').then((v) => (isObj(v) ? v : {})), {
  every: (v) => (v?.job?.state === 'running' ? EVERY : 0),
  retry: 3000,
});

/** The devices whose manufacturer has a list, by name. @returns {any[]} */
export const updatable = () => Object.entries(isObj(firmware.value?.devices) ? firmware.value.devices : {})
  .map(([id, d]) => ({ ...d, id })).sort((a, b) => String(a.name).localeCompare(String(b.name)));
export const firmwareTitle = () => t('title');

/** The newer version of a device that waits for the user, as a link to where it is installed. @param {string} id */
export function firmwareLink(id) {
  const d = isObj(firmware.value?.devices) ? firmware.value.devices[id] : null;
  return d?.newest && !d.choice ? html` · <a href="#/settings/updates">${t('ready', { v: d.newest })}</a>` : nothing;
}

/** @param {any} d @param {'later' | 'skip' | 'offer'} choice */
async function decide(d, choice) {
  try {
    firmware.set(await api.post('/api/firmware/choice', { maker: d.maker, product: d.product, version: d.newest, choice }));
    emit('update-changed');
  } catch (e) {
    reportError(e, t('couldntChoose'));
  }
}

/** @param {{ maker: string, product: string }} what @param {string} version */
async function begin(what, version) {
  try {
    firmware.set(await api.post('/api/firmware/install', { maker: what.maker, product: what.product, version }));
    watchFirmware();
  } catch (e) {
    reportError(e, t('couldntInstall'));
  }
}

/** @param {any} d @param {any} f  one of its versions @param {boolean} back */
async function install(d, f, back) {
  const names = { name: d.name, v: f.version };
  // A laptop on its battery (below 30 % the service refuses).
  const battery = isObj(firmware.value?.on_battery) ? firmware.value.on_battery : null;
  const percent = typeof battery?.percent === 'number' ? battery.percent : null;
  const onBattery = battery ? (percent === null ? t('onBatteryNoCharge') : t('onBattery', { percent })) : '';
  const ok = await confirmDialog({
    heading: t(back ? 'askBack' : 'ask', names), message: [t('askText', { n: num(d.minutes, 5) }), onBattery].filter(Boolean).join(' '),
    confirm: back ? t('backTo', names) : t('install'), danger: false,
  });
  if (ok) await begin(d, f.version);
}

/** The device of a cut-off update isn't here any more: asked once, then its note and kept file go. @param {{ maker: string, product: string, name: string }} open */
async function forgetCutOff(open) {
  const ok = await confirmDialog({ heading: t('askGone', { name: open.name }), message: t('askGoneText'), confirm: t('forget'), danger: false });
  if (!ok) return;
  try {
    firmware.set(await api.post('/api/firmware/forget', { maker: open.maker, product: open.product }));
  } catch (e) {
    reportError(e, t('couldntForget'));
  }
}

/** Whether two firmware versions are the same, whatever zeros one leaves out at its end. @param {unknown} a @param {unknown} b */
const sameVersion = (a, b) => String(a ?? '').replace(/(\.0+)+$/, '') === String(b ?? '').replace(/(\.0+)+$/, '');

/** An address of the manufacturer's, for a link. @param {unknown} u */
const link = (u) => (/^https:\/\//.test(String(u || '')) ? String(u) : '');

/** @param {any} d */
function choiceBadge(d) {
  if (d.choice?.kind === 'skip') return html`<cd-badge>${t('skipped')}</cd-badge>`;
  if (d.choice?.kind !== 'later') return nothing;
  return html`<cd-badge>${t('untilThen', { date: formatDate(new Date(num(d.choice.until, 0) * 1000), { day: 'numeric', month: 'short' }) })}</cd-badge>`;
}

/** @param {any} d @param {any} newest */
function buttons(d, newest) {
  const off = !onThisPc() || firmware.value?.job?.state === 'running';
  const versions = /** @type {any[]} */ (Array.isArray(d.versions) ? d.versions : []);
  const kind = d.choice?.kind ?? '';
  // The one the newest needs first, if it can be installed: the row's own button.
  const needed = newest?.cannot === 'not_for_it' && newest.from ? versions.find((f) => sameVersion(f.version, newest.from) && !f.installed && !f.cannot) : null;
  const others = versions.filter((f) => f !== newest && f !== needed && !f.installed && !f.cannot);
  const has = versions.find((f) => f.installed);
  const shown = newest ?? has;
  /** @type {import('./kit/menu.js').MenuItem[]} */
  const more = [
    ...(shown?.notes ? [{ label: t('news'), run: () => { openReleaseNotes({ version: shown.version, notes: shown.notes, url: shown.page, published_at: shown.date }, { heading: t('newsOf', { name: d.name, v: shown.version }) }); } }] : []),
    ...(newest && !kind ? [{ label: t('later'), disabled: !onThisPc(), run: () => decide(d, 'later') }] : []),
    ...(newest && kind !== 'skip' ? [{ label: t('skip'), disabled: !onThisPc(), run: () => decide(d, 'skip') }] : []),
    ...(newest && kind ? [{ label: t('offer'), disabled: !onThisPc(), run: () => decide(d, 'offer') }] : []),
    // Whatever was wrong with the new one: every version that can be installed is here,
    // a step back only when it is older than the installed one.
    ...others.map((f) => (f.older === true
      ? { label: t('backTo', { v: f.version }), disabled: off, run: () => install(d, f, true) }
      : { label: t('installOf', { v: f.version }), disabled: off, run: () => install(d, f, false) })),
  ];
  const page = link(newest?.page);
  return html`${!newest ? nothing
    : needed ? html`<cd-button small ?primary=${!kind} label=${t('installOf', { v: needed.version })} ?disabled=${off} @click=${() => install(d, needed, false)}></cd-button>`
    : newest.cannot === 'elsewhere' && page ? html`<cd-button small label=${t('page')} href=${page}></cd-button>`
      : newest.cannot ? nothing
        : html`<cd-button small ?primary=${!kind} label=${t('install')} full-label=${t('installOf', { v: newest.version })} ?disabled=${off} @click=${() => install(d, newest, false)}></cd-button>`}
    ${more.length ? html`<cd-menu label=${t('more', { name: d.name })} placement="bottom-end" .items=${more}><cd-button small ghost icon-only icon="more" label=${t('more', { name: d.name })}></cd-button></cd-menu>` : nothing}`;
}

/** A device's row on Settings › Updates. @param {any} d  one of `updatable()` */
export function firmwareRow(d) {
  const newest = (d.versions ?? []).find((/** @type {any} */ f) => f.version === d.newest) ?? null;
  const ready = newest && !d.choice;
  const text = newest ? t('ready', { v: newest.version }) : [d.installed, t('upToDate')].filter(Boolean).join(' · ');
  const locked = newest?.cannot === 'experimental';
  const notes = [
    d.withdrawn ? t('withdrawn', { why: d.withdrawn }) : '',
    newest?.cannot === 'not_for_it' && newest.from ? t('from', { v: newest.from }) : '',
  ].filter(Boolean);
  return html`<cd-setting-row dense id=${`setting-firmware-${d.id}`} data-firmware=${d.id} heading=${d.name}
    .content=${html`<span class="st-val grow" role="status">${ready ? html`<i class="st-dot" data-tone=${d.withdrawn || newest.kind === 'security' ? 'warn' : 'accent'}></i>` : nothing}${text}</span>
      ${newest?.kind === 'security' ? html`<cd-badge tone="warn">${t('security')}</cd-badge>` : newest?.kind === 'recommended' ? html`<cd-badge>${t('recommended')}</cd-badge>` : nothing}
      ${choiceBadge(d)}${buttons(d, newest)}`}
    .below=${notes.length || locked ? html`<cd-note tone="warn">${icon('warn')}<p class="kit-note-text">${notes.join(' ')}${locked ? html` ${t('experimental')} <a href="#/modules/experimental">${t('experimentalLink')}</a>` : nothing}</p></cd-note>` : null}></cd-setting-row>`;
}

/* ─── The banner on every page ─── */

/** What the banner says about the service's answer, if anything. @param {any} v @returns {Omit<import('./shell/banners.js').Banner, 'key'> | null} */
export function firmwareBanner(v) {
  const j = isObj(v?.job) ? v.job : null;
  const names = { name: j?.name, v: j?.to, n: num(j?.percent, 0) };
  if (j?.state === 'running') {
    return { tone: 'info', heading: t(j.restarting ? 'restarting' : 'running', names), text: t('runningText') };
  }
  const open = Array.isArray(v?.interrupted) ? v.interrupted[0] : null;
  if (open) {
    const why = j?.state === 'failed' && j.at === open.at && j.error ? `${sentenceCase(String(j.error))}. ` : '';
    return {
      tone: 'warn', heading: t('cutOff', { name: open.name }), text: `${why}${t('cutOffText')}`,
      // No cross: it matters. Only who hasn't got the device any more puts it away.
      actions: onThisPc() ? html`${open.to ? html`<cd-button small primary label=${t('finish')} @click=${() => begin(open, open.to)}></cd-button>` : nothing}
        <cd-button small label=${t('gone')} @click=${() => forgetCutOff(open)}></cd-button>` : nothing,
    };
  }
  if (j?.state !== 'failed' || storage.get(DISMISSED, 0) === j.at) return null;
  return { tone: 'bad', heading: t('failed', names), text: sentenceCase(String(j.error ?? '')), dismissible: true, onDismiss: () => storage.set(DISMISSED, j.at) };
}

let watching = false;
/** The update a page saw running: its end is said once. */
let ran = 0;

/** Follows an update that runs or was cut off, on every page: the shell calls it when the service has one. */
export function watchFirmware() {
  if (watching) { firmware.refresh(); return; }
  watching = true;
  effect(() => {
    const v = firmware.value;
    if (v === undefined) return;
    setBanner('firmware', firmwareBanner(v));
    const j = v.job;
    if (j?.state === 'running') { ran = j.at; return; }
    if (!j || ran !== j.at) return;
    ran = 0;
    if (j.state === 'done') toast(t('done', { name: j.name, v: j.to }), { kind: 'ok' });
    loadDevices(true).catch(() => {});
    emit('update-changed');
  });
  firmware.use(new AbortController().signal);
}
