// @ts-check
// Settings › Updates: which version runs, the next one (a check and an install now,
// later or never, what's new), what happens on its own, and where the releases come
// from; the older versions are update-versions.js's.
// Settings › General: how long Candela runs, and quitting it the proper way. GitHub is asked by the service alone, and for the release
// notes only when they are opened (updates.js, openReleaseNotes).

import { html, nothing } from '../../base/lit.js';
import { api, LONG_TIMEOUT } from '../../lib/api.js';
import { fmtAgo, fmtUptime, sentenceCase } from '../../lib/format.js';
import { backoff, isObj, num } from '../../lib/util.js';
import { emit, serviceNow } from '../../core.js';
import { INSTALLING, openReleaseNotes } from '../../updates.js';
import { confirmDialog } from '../../kit/dialog.js';
import { toast } from '../../kit/toast.js';
import '../../kit/segmented.js';
import '../../kit/button.js';
import '../../kit/menu.js';
import '../../kit/display.js';
import { status } from '../../state.js';
import { codeOf, row, switchRow, val } from './board.js';
import { Source } from './source.js';
import { t as words, here, setSetting, settings, value } from './store.js';
import { formatDate, messages } from '../../lib/i18n.js';

const t = messages('settings.updates', {
  version: 'Version',
  check: 'Check now',
  install: 'Install {v}',
  installAdmin: 'Install with administrator rights',
  whatsNew: 'What’s new in this version',
  newIn: 'What’s new in {v}',
  signed: 'Signed',
  notSigned: 'Not signed',
  checkUpdates: 'Check for updates',
  checkWhen: 'Soon after Candela starts, then every six hours.',
  auto: 'Install automatically',
  autoRestarts: 'Restarts Candela, so the lighting pauses for a few seconds; never while a game runs.',
  repo: 'Release repository',
  repoConfig: 'Set in the configuration file only (updates.repo).',
  repoLocked: 'Candela’s own releases while updates are installed with administrator rights, so no other program can choose what runs with them{own}.',
  channel: 'Channel',
  channelBeta: 'Beta gets new things first, with rough edges.',
  channelHelp: 'Back on stable, a beta stays until the release that follows it.',
  prerelease: 'Pre-releases',
  prereleaseText: 'Also install versions marked as pre-release.',
  older: 'Updates',
  newVersion: 'New version',
  ready: '{v} ready',
  installIt: 'Install',
  more: 'More for {v}',
  later: 'Later',
  skip: 'Skip this version',
  offer: 'Offer it again',
  laterSaid: 'Candela asks about {v} again in a week',
  skipSaid: 'Candela {v} is skipped; the next version is offered again',
  offerSaid: 'Candela {v} is offered again',
  undo: 'Undo',
  untilThen: 'Until {date}',
  untilThenText: 'Candela asks again on {date}',
  skipped: 'Skipped',
  couldntChoose: 'Couldn’t keep that',
  wentBack: 'You went back from Candela {v}. This version stays until you update again.',
  again: 'Update again',
  backFrom: 'Back from {v}',
  news: 'What’s new',
  noUpdater: 'This service version can’t update itself.',
  restarting: 'Candela is restarting with the new version…',
  askFailed: 'Couldn’t ask the updater: {why} Trying again…',
  noAnswer: 'The updater didn’t answer',
  failed: '{what}: {why}',
  asking: 'Asking the updater…',
  installed: 'Installed. Candela is restarting with the new version…',
  downloading: 'Downloading {what}… {pct} %',
  theUpdate: 'the update',
  installingAdmin: 'Installing with administrator rights once Windows has asked for them (its prompt may wait in the taskbar)…',
  installing: 'Installing…',
  confirming: 'Confirm it in the window Candela opened (it may wait in the taskbar)…',
  checking: 'Checking…',
  noPackage: 'Updates aren’t built for this platform.',
  availableAuto: 'Version {v} is available and installs on its own when no game is running.',
  upToDate: 'Up to date (checked {ago}).',
  notChecked: 'Not checked yet.',
  checkedAgo: 'Checked {ago}',
  couldntAdmin: 'Couldn’t install with administrator rights',
  rolledBack: 'Candela {v} didn’t work, so this version came back.',
  rolledBackText: '{why}It isn’t installed on its own; Install installs it anyway.',
  settingsBefore: ' Your settings from before going back are in the backup {name}.',
  updatedFrom: 'Updated from {v}',
  repoIgnored: '; updates.repo ({repo}) in the configuration file doesn’t count then',
  channelSaid: 'Channel: {label}',
  stable: 'Stable',
  beta: 'Beta',
  running: 'Running',
  runningOn: 'On {platform}',
  runningFor: 'for {uptime}',
  runningOnFor: 'On {platform} for {uptime}',
  quit: 'Quit Candela',
  quitText: 'Hands every device back to its own lighting, so other apps can take over.',
  quitHelp: 'Ending Candela in Task Manager skips that and can leave devices stuck on their last colours until a restart.',
  quitAsk: 'Quit Candela?',
  quitAskText: 'Every device goes back to its own lighting and this website stops answering until Candela is started again (Start menu or tray icon).',
  quitAskHere: 'Every device goes back to its own lighting and this website stops answering until Candela is started again.',
  quitting: 'Candela is quitting; devices are handed back',
  cant: 'This service version can’t quit from here: {why}',
  quitIt: 'Quit',
  quitCouldnt: 'Couldn’t quit Candela: {why}',
});
const PLATFORMS = /** @type {Record<string, string>} */ ({ windows: 'Windows', linux: 'Linux', macos: 'macOS' });
const CHANNELS = [
  { value: 'stable', label: t('stable') },
  { value: 'beta', label: t('beta') },
];
/** Where Candela runs and for how long. @param {Record<string, any> | null} st */
function runningText(st) {
  const v = { platform: st?.platform ? PLATFORMS[st.platform] ?? st.platform : '', uptime: st?.uptime_s != null ? fmtUptime(serviceNow()) : '' };
  if (v.platform) return t(v.uptime ? 'runningOnFor' : 'runningOn', v);
  return v.uptime ? t('runningFor', v) : '?';
}

export const BUSY = ['checking', 'confirming', 'downloading', 'installing', 'restarting'];

/**
 * What the updater does (`GET /api/update`): asked again only while it works.
 * While Candela restarts into an update the service doesn't answer: asked on,
 * less and less often (the page loads the new version once it runs).
 */
export const updater = new Source(() => api.get('/api/update').then((st) => (isObj(st) ? st : {})), {
  every: (st) => (!BUSY.includes(st.state) ? 0 : st.state === 'restarting' ? 3000 : 800),
  retry: (failures) => backoff(failures, 1000, 15000),
});

/**
 * Installs the version `body` names, or else the newest; with administrator rights
 * where that takes them.
 * @param {any} button @param {{ version: string, settings?: boolean } | undefined} [body] @param {string} [what]
 */
export const install = (button, body, what) => (updater.value?.needs_admin === true
  ? run(button, '/api/update/install_admin', what ?? t('couldntAdmin'), body)
  : run(button, '/api/update/install', what, body));

/** @param {any} button  busy meanwhile (null: from a menu) @param {string} url @param {string} [what] @param {unknown} [body] */
async function run(button, url, what = t('noAnswer'), body = undefined) {
  const installing = url !== '/api/update/check';
  if (installing) sessionStorage.setItem(`candela.${INSTALLING}`, String(Date.now()));
  const work = async () => {
    try {
      const st = await api.post(url, body, { timeout: LONG_TIMEOUT });
      if (isObj(st)) updater.set(st);
    } catch (err) {
      if (installing) sessionStorage.removeItem(`candela.${INSTALLING}`);
      toast(t('failed', { what, why: err?.message }), { kind: 'error' });
    }
  };
  await (button ? button.run(work) : work());
  emit('update-changed');
  updater.refresh();
}

/**
 * Keeps what the user decided about version `v`, with Undo.
 * @param {string} v @param {'later' | 'skip' | 'offer'} choice
 */
async function decide(v, choice) {
  try {
    const st = await api.post('/api/update/choice', { version: v, choice });
    if (isObj(st)) updater.set(st);
    toast(t(`${choice}Said`, { v }), { kind: 'ok', action: choice === 'offer' ? undefined : { label: t('undo'), run: () => decide(v, 'offer') } });
  } catch (err) {
    toast(t('failed', { what: t('couldntChoose'), why: err?.message }), { kind: 'error' });
  }
  emit('update-changed');
}

/** What the user decided about the version available. @param {any} choice */
function choiceBadge(choice) {
  if (choice?.kind === 'skip') return html`<cd-badge>${t('skipped')}</cd-badge>`;
  if (choice?.kind !== 'later') return nothing;
  const on = (/** @type {'short' | 'long'} */ month) => ({ date: formatDate(new Date(num(choice.until, 0) * 1000), { day: 'numeric', month }) });
  return html`<cd-badge title=${t('untilThenText', on('long'))}>${t('untilThen', on('short'))}</cd-badge>`;
}

/** What the updater does now. @returns {string} */
function stateText() {
  const st = updater.value;
  const failed = updater.failed.value;
  if (failed === 'missing') return t('noUpdater');
  if (failed) return ['restarting', 'installing'].includes(st?.state) ? t('restarting') : t('askFailed', { why: failed });
  if (!st) return t('asking');
  const a = isObj(st.available) ? st.available : null;
  const admin = st.needs_admin === true;
  let text;
  if (st.state === 'restarting') text = t('installed');
  else if (st.state === 'downloading') text = t('downloading', { what: st.installing || (a ? a.version : t('theUpdate')), pct: Math.round(num(st.progress, 0) * 100) });
  else if (st.state === 'installing') text = admin ? t('installingAdmin') : t('installing');
  else if (st.state === 'confirming') text = t('confirming');
  else if (st.state === 'checking') text = t('checking');
  else if (!st.package) text = t('noPackage');
  else if (a) text = st.choice ? a.version : t('ready', { v: a.version });
  // (A failed check counts as one: what went wrong is under the row.)
  else if (st.checked_at) text = t(st.error ? 'checkedAgo' : 'upToDate', { ago: fmtAgo(Math.max(0, Date.now() / 1000 - st.checked_at)) });
  else text = t('notChecked');
  return text;
}

/** The version running, and what the updater does or has ready. */
export function versionRows() {
  if (!isObj(settings.value?.updates)) return html`<div class="settings-in-card"><cd-note text=${words('older', { what: t('older') })}></cd-note></div>`;
  const st = updater.value;
  const version = status.value?.version;
  const a = isObj(st?.available) ? st.available : null;
  const busy = BUSY.includes(st?.state) || !!updater.failed.value;
  const admin = st?.needs_admin === true;
  const windows = status.value?.platform === 'windows';
  const off = !here();
  const back = isObj(st?.rolled_back) ? st.rolled_back : null;
  const state = stateText();
  const ready = !!a && !busy;
  const kind = isObj(st?.choice) ? st.choice.kind : '';
  const stayed = typeof st?.went_back_from === 'string' ? st.went_back_from : '';
  /** @type {import('../../kit/menu.js').MenuItem[]} */
  const more = [
    { label: t('newIn', { v: a?.version }), run: () => { openReleaseNotes(/** @type {any} */ (a)); } },
    ...(kind ? [] : [{ label: t('later'), run: () => decide(a.version, 'later') }]),
    ...(kind === 'skip' || kind === 'went_back' ? [] : [{ label: t('skip'), run: () => decide(a.version, 'skip') }]),
    ...(kind && kind !== 'went_back' ? [{ label: t('offer'), run: () => decide(a.version, 'offer') }] : []),
    { label: t('check'), run: () => run(null, '/api/update/check') },
  ];
  // Why it isn't on its own, or needs Windows' prompt, behind "?".
  const how = [ready && !kind && !admin && value(['updates', 'auto_install']) ? t('availableAuto', { v: a.version }) : '', admin && st?.note ? String(st.note) : ''].filter(Boolean).join(' ');
  return html`${row({
    id: 'version', heading: t('version'), anywhere: true,
    // Why it isn't signed, behind "?" (the badge says that it isn't).
    help: st?.signed === false && st?.signing_note ? String(st.signing_note) : '',
    aside: stayed ? t('backFrom', { v: stayed }) : st?.updated_from ? t('updatedFrom', { v: st.updated_from }) : '',
    content: html`${val(version || '?')}${typeof st?.signed === 'boolean' ? html`<cd-badge tone=${st.signed ? 'ok' : ''}>${st.signed ? t('signed') : t('notSigned')}</cd-badge>` : nothing}
      ${version ? html`<cd-button small ghost label=${t('news')} full-label=${t('whatsNew')} @click=${() => openReleaseNotes({ version })}></cd-button>` : nothing}`,
  })}
  ${row({
    id: 'update-now', heading: t('newVersion'), help: how,
    content: html`<span class="st-val grow" role="status" title=${state}>${ready && !kind ? html`<i class="st-dot" data-tone="accent"></i>` : nothing}${state}</span>
      ${ready ? choiceBadge(st?.choice) : nothing}
      ${ready && (!admin || windows) ? html`<cd-button small ?primary=${!kind || kind === 'went_back'} label=${kind === 'went_back' ? t('again') : t('installIt')} full-label=${admin ? t('installAdmin') : t('install', { v: a.version })} ?disabled=${off}
        @click=${(/** @type {Event} */ e) => install(e.currentTarget)}></cd-button>` : nothing}
      ${ready ? html`<cd-menu label=${t('more', { v: a.version })} placement="bottom-end" .items=${more}><cd-button small ghost icon-only icon="more" label=${t('more', { v: a.version })} ?disabled=${off}></cd-button></cd-menu>`
    : html`<cd-button small label=${t('check')} ?disabled=${busy || off}
        @click=${(/** @type {Event} */ e) => run(e.currentTarget, '/api/update/check')}></cd-button>`}`,
    below: st?.error && !busy ? html`<cd-note tone="warn" text=${sentenceCase(String(st.error))}></cd-note>` : stayed ? html`<cd-note text=${t('wentBack', { v: stayed })}></cd-note>` : back ? html`<cd-note tone="warn" heading=${t('rolledBack', { v: back.version })}
      text=${t('rolledBackText', { why: back.reason ? `${sentenceCase(String(back.reason).replace(/\.$/, ''))}. ` : '' })
        + (typeof back.settings_backup === 'string' ? t('settingsBefore', { name: back.settings_backup }) : '')}></cd-note>` : null,
  })}`;
}

/** What happens on its own, and which versions count. */
export function automaticRows() {
  const u = settings.value?.updates;
  if (!isObj(u)) return nothing;
  return html`${typeof u.channel === 'string' ? row({
      id: 'channel', heading: t('channel'), help: `${t('channelBeta')} ${t('channelHelp')}`,
      content: html`<cd-segmented small label=${t('channel')} hide-label .options=${CHANNELS} .value=${String(value(['updates', 'channel']))} ?disabled=${!here()}
        @change=${(/** @type {Event} */ e) => setSetting('channel', ['updates', 'channel'], /** @type {any} */ (e.currentTarget).value, {
          said: (v) => t('channelSaid', { label: CHANNELS.find((c) => c.value === v)?.label ?? String(v) }),
        })}></cd-segmented>`,
    }) : switchRow({ id: 'channel', path: ['updates', 'prerelease'], heading: t('prerelease'), help: t('prereleaseText') })}
    ${switchRow({ id: 'update-check', path: ['updates', 'check'], heading: t('checkUpdates'), help: t('checkWhen') })}
    ${switchRow({ id: 'auto-install', path: ['updates', 'auto_install'], heading: t('auto'), help: t('autoRestarts') })}`;
}

/** Where the releases come from: the repository. Nothing from a service without updates. */
export function updateSourceRows() {
  const u = settings.value?.updates;
  if (!isObj(u)) return nothing;
  const st = updater.value;
  const own = u.repo && st?.repo && u.repo !== st.repo ? t('repoIgnored', { repo: u.repo }) : '';
  return html`${row({
    id: 'repo', heading: t('repo'), anywhere: true, help: st?.repo_locked ? t('repoLocked', { own }) : t('repoConfig'),
    content: codeOf(String((typeof st?.repo === 'string' && st.repo) || u.repo || '?')),
  })}`;
}

async function quit() {
  const ok = await confirmDialog({ heading: t('quitAsk'), message: t(onWindows() ? 'quitAskText' : 'quitAskHere'), confirm: t('quitIt'), danger: false });
  if (!ok) return;
  try {
    await api.post('/api/shutdown');
    toast(t('quitting'), { kind: 'ok' });
  } catch (e) {
    toast(t(e?.missing ? 'cant' : 'quitCouldnt', { why: e?.message }), { kind: 'error' });
  }
}

/** Whether Candela runs on Windows, with its Start menu and Task Manager. */
const onWindows = () => status.value?.platform === 'windows';

/** How long Candela has run and where, and quitting it: shown even without the updater's settings. */
export const candelaRows = () => html`
  ${row({ id: 'about-version', heading: t('running'), anywhere: true, content: val(runningText(status.value)) })}
  ${row({
    id: 'quit', heading: t('quit'), help: onWindows() ? `${t('quitText')} ${t('quitHelp')}` : t('quitText'),
    content: html`<cd-button small icon="power" label=${t('quitIt')} full-label=${t('quit')} ?disabled=${!here()} @click=${quit}></cd-button>`,
  })}`;
