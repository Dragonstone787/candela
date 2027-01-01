// @ts-check
// Settings › Expert: the debug log and the terminal that shows it, the recent log
// (whole in a side sheet), where Candela's files are, your own game adapters (a
// change restarts the game integrations, so it waits for Apply), and the engine's
// numbers with the CPU and memory Candela's threads use (a side sheet). Settings
// from a newer service that this website doesn't know have a card of their own.

import { html, nothing, ref, signal } from '../../base/lit.js';
import { api } from '../../lib/api.js';
import { fmtFixed, fmtNum, fmtUptime, humanize } from '../../lib/format.js';
import { isObj, num } from '../../lib/util.js';
import { live, on, serviceNow, store } from '../../core.js';
import '../../kit/button.js';
import { connection, status } from '../../state.js';
import { copy } from './parts.js';
import { privateText } from '../../kit/secret.js';
import { codeOf, opener, row, switchRow, val, valueRow } from './board.js';
import { Source } from './source.js';
import { t as words, here, settings } from './store.js';
import { formatNumber, messages } from '../../lib/i18n.js';

/** Settings of /api/settings' games that have their own place (the rest show here). */
const GAMES_ELSEWHERE = new Set(['adapters', 'war_thunder', 'auto_profiles', 'chroma', 'logitech', 'lightfx', 'corsair', 'steelseries', 'asus', 'lighting', 'companions']);

const tr = messages('settings.developer', {
  debug: 'Debug log',
  debugWhat: 'What drivers send and receive, and why a device or sensor isn’t found. The log grows faster.',
  levelShort: 'Set by RUST_LOG for this run',
  levelText: 'Set by the RUST_LOG environment variable for this run, so the debug log switch has no effect.',
  console: 'Show terminal',
  consoleText: 'Opens a window that shows the log live while Candela runs. Closing it turns this off; Candela keeps running.',
  inTerminal: 'Candela runs in a terminal already, which shows the log.',
  inTerminalShort: 'In a terminal already',
  logFile: 'Log file',
  recent: 'Recent log',
  recentText: 'The last 400 lines, newest at the bottom.',
  refresh: 'Refresh',
  logCopied: 'Log copied',
  logHere: 'The log is shown on the PC Candela runs on.',
  config: 'Configuration file',
  adapters: 'Adapters folder',
  userAdapters: 'User adapters',
  userAdaptersText: 'Loads your own game integrations from the adapters folder.',
  pathCopied: 'Path copied',
  copyPath: 'Copy path',
  copyPathOf: 'Copy path: {name}',
  diagnostics: 'Diagnostics',
  rates: 'Rates on Monitor',
  ratesText: 'How often Candela sends each device its lighting, as readings with that device on the Monitor page.',
  diagnosticsText: 'The engine’s numbers, for when something is slow.',
  threads: 'CPU and memory of Candela',
  use: '{pct} CPU, {memory}',
  measuring: 'Measuring CPU and memory…',
  older: 'The developer settings',
  loading: 'Loading…',
  nothingLogged: 'Nothing logged yet.',
  logOlder: 'This service version can’t show its log here.',
  logCouldnt: 'Couldn’t load the log: {why}',
  threadsOlder: 'This service version can’t measure its threads.',
  threadsCouldnt: 'Couldn’t measure: {why}',
  connection: 'Connection',
  frameRate: 'Frame rate',
  fps: '{fps} fps (target {target})',
  renderTime: 'Render time',
  leds: 'LEDs',
  devices: 'Devices',
  runningFor: 'Running for',
  version: 'Version',
  versionText: 'Candela {v}',
  versionOn: 'Candela {v} on {platform}',
  demoOn: '{version}, demo devices on',
  cpu: 'CPU',
  ofOneCore: '{pct} of one core',
  ofAll: ', {pct} of all {cores}',
  memory: 'Memory',
  thread: 'Thread',
  threadCpu: 'CPU, % of one core',
  otherName: { one: '{n} other name', other: '{n} other names' },
  under: 'under 0.01 %',
  over: 'Over the last {s} seconds. With this page open the service sends it live numbers, so it does a little more than with no window open.',
  copy: 'Copy',
  logLines: 'Recent log lines',
  connLive: 'Live updates',
  connConnecting: 'Connecting',
  connOffline: 'Offline',
  connPaused: 'Paused while hidden',
});
/** Settings of /api/settings this page shows elsewhere (or never, as `smbus`). */
const KNOWN = new Set(['bind', 'fps', 'brightness', 'profile_fade_ms', 'demo', 'hid', 'experimental_drivers', 'hold_in_games', 'modules', 'tray_icon',
  'openrgb', 'sensors', 'games', 'screen', 'smbus', 'updates', 'developer', 'developer_status', 'sensor_parts', 'effective', 'config_path', 'startup', 'optional_modules', 'tailscale']);
const CONNECTION = /** @type {Record<string, string>} */ ({ live: tr('connLive'), connecting: tr('connConnecting'), offline: tr('connOffline'), paused: tr('connPaused') });

/** This version of Candela, where it runs, and whether the demo devices are on. @param {any} st */
function versionText(st) {
  const v = tr(st.platform ? 'versionOn' : 'versionText', { v: st.version || '?', platform: st.platform });
  return st.demo ? tr('demoOn', { version: v }) : v;
}

/** @param {number} v */
const pct = (v) => `${fmtFixed(v, v < 1 ? 2 : 1)} %`;
/** @param {number} b */
const mb = (b) => `${fmtFixed(b / 1048576)} MB`;

/** Settings of a newer service this website doesn't know. */
export const otherKeys = () => Object.keys(settings.value || {}).filter((k) => !KNOWN.has(k));

/** The log's lines (this PC's only). @param {number} n */
const logLines = async (n) => { const r = await api.get(`/api/log?lines=${n}`); return /** @type {string[]} */ (Array.isArray(r?.lines) ? r.lines : []); };
/** The newest line, for its row. */
export const lastLine = new Source(() => logLines(1), { when: here });
/** The recent log, for its sheet. */
export const recentLog = new Source(() => logLines(400), { when: here });

/** Where the user's game adapters are. */
export const adaptersDir = new Source(async () => { const a = await api.get('/api/adapters'); return typeof a?.dir === 'string' ? a.dir : ''; });

/** How long the service measures its threads: short for the first answer. */
let window_ms = 2000;
/** CPU by thread and the memory in use, measured by the service a few seconds at a time: on and on while the sheet shows them. */
export const threads = new Source(async () => {
  const r = await api.get(`/api/diagnostics/threads?ms=${window_ms}`);
  window_ms = 5000;
  return isObj(r) ? r : {};
}, { liveOnly: true, every: () => 1, retry: 10000 });

/** The engine's numbers come with the live connection: drawn again with each while something shows them. */
const ticks = signal(0);
/** @param {AbortSignal} life */
export const watchEngine = (life) => on('stats', () => { ticks.value++; }, life);

/** What the log says, or why it doesn't show. @param {Source<string[]>} source */
function logText(source) {
  if (!here()) return tr('logHere');
  const failed = source.failed.value;
  if (failed && !source.value) return failed === 'missing' ? tr('logOlder') : tr('logCouldnt', { why: failed });
  return !source.value ? tr('loading') : source.value.length ? source.value.join('\n') : tr('nothingLogged');
}

const threadsNote = () => {
  const failed = threads.failed.value;
  return failed === 'missing' ? tr('threadsOlder') : failed ? tr('threadsCouldnt', { why: failed }) : tr('measuring');
};

/** A path with a button that copies it. @param {string} id @param {string} heading @param {string} path */
const pathRow = (id, heading, path) => row({
  id, heading, anywhere: true,
  content: html`${codeOf(path || '?')}<cd-button small ghost icon-only icon="copy" label=${tr('copyPath')} full-label=${tr('copyPathOf', { name: heading })}
    ?disabled=${!path} @click=${() => copy(path, tr('pathCopied'))}></cd-button>`,
});

/** The Log card's rows. */
export function logRows() {
  const dev = settings.value?.developer;
  const ds = isObj(settings.value?.developer_status) ? settings.value.developer_status : {};
  return html`
    ${isObj(dev) ? switchRow({
      id: 'debug-log', path: ['developer', 'debug_log'], heading: tr('debug'), help: [tr('debugWhat'), ds.level_from_env ? tr('levelText') : ''].filter(Boolean).join(' '),
      aside: ds.level_from_env ? tr('levelShort') : '',
    }) : row({ id: 'debug-log', heading: tr('debug'), content: val(words('older', { what: tr('older') }), { dim: true }) })}
    ${ds.console_available ? switchRow({ id: 'console', path: ['developer', 'console'], heading: tr('console'), help: tr('consoleText') })
      : ds.in_terminal ? row({ id: 'console', heading: tr('console'), anywhere: true, help: tr('inTerminal'), content: val(tr('inTerminalShort'), { dim: true }) }) : nothing}
    ${row({ id: 'recent-log', heading: tr('recent'), help: tr('recentText'), content: opener('#/settings/expert/recent-log', tr('recent'), logText(lastLine).split('\n').pop() ?? '') })}
    ${ds.log_file ? pathRow('log-file', tr('logFile'), String(ds.log_file)) : nothing}`;
}

/** The sheet of the recent log. */
export function logSheet() {
  const text = logText(recentLog);
  return html`<div class="settings-line">
      <cd-button small icon="refresh" label=${tr('refresh')} ?disabled=${!here()} @click=${() => recentLog.refresh()}></cd-button>
      <cd-button small icon="copy" label=${tr('copy')} ?disabled=${!here() || !recentLog.value} @click=${() => copy(text, tr('logCopied'))}></cd-button></div>
    <pre class="settings-log" tabindex="0" aria-label=${tr('logLines')} ${ref(atEnd)}>${privateText(newestShown(text))}</pre>`;
}

/** The log's element, while the sheet shows it. @type {Element | undefined} */
let pre;
/** The newest lines, at the bottom, show. */
const toEnd = () => requestAnimationFrame(() => { if (pre) pre.scrollTop = pre.scrollHeight; });
/** @param {Element | undefined} el */
const atEnd = (el) => { pre = el; toEnd(); };
/** The text drawn last. */
let drawn = '';
/** @param {string} text */
function newestShown(text) {
  if (text !== drawn) toEnd();
  drawn = text;
  return text;
}

/** The Files card's rows: where Candela keeps its settings, and the user's game adapters. */
export function fileRows() {
  const s = settings.value || {};
  const games = s.games;
  // Game settings no page shows (from a newer service), beside the adapters.
  const extra = isObj(games) ? Object.keys(games).filter((k) => !GAMES_ELSEWHERE.has(k)) : [];
  // Other computers aren't told the path (it holds the account's name).
  const config = String(s.config_path || status.value?.config_path || '');
  return html`${config ? pathRow('config-file', tr('config'), config) : nothing}
    ${adaptersDir.value ? pathRow('adapters-folder', tr('adapters'), adaptersDir.value) : nothing}
    ${isObj(games) && 'adapters' in games ? switchRow({
      id: 'adapters', path: ['games', 'adapters'], heading: tr('userAdapters'), help: tr('userAdaptersText'), group: 'games',
    }) : nothing}
    ${extra.map((k) => valueRow({ id: `games-${k}`, heading: humanize(k), path: ['games', k], group: 'games' }))}`;
}

/** The Speed card's rows of the engine: what it uses, and its rates among the readings. */
export function speedRows() {
  const r = threads.value;
  const dev = settings.value?.developer;
  const memory = typeof r?.memory_bytes === 'number' ? mb(r.memory_bytes) : '–';
  const text = typeof r?.cpu_pct === 'number' ? tr('use', { pct: pct(r.cpu_pct / Math.max(1, num(r.cores, 1))), memory }) : threadsNote();
  return html`${row({ id: 'diagnostics', heading: tr('diagnostics'), anywhere: true, help: tr('diagnosticsText'), content: opener('#/settings/expert/diagnostics', tr('diagnostics'), text) })}
    ${isObj(dev) && 'show_update_rates' in dev ? switchRow({ id: 'update-rates', path: ['developer', 'show_update_rates'], heading: tr('rates'), help: tr('ratesText') }) : nothing}`;
}

/** The settings of a newer service. */
export const otherRows = () => otherKeys().map((k) => valueRow({ id: `other-${k}`, heading: humanize(k), path: [k] }));

/** The sheet of the engine's numbers and the threads'. */
export const diagnosticsSheet = () => html`${engineNumbers()}<h3 class="st-sub" id="setting-threads">${tr('threads')}</h3>${threadsTable()}`;

function engineNumbers() {
  void ticks.value;
  void connection.value;
  const st = status.value || {};
  const s2 = store.stats;
  const rows = [
    [tr('connection'), CONNECTION[live.state] || live.state],
    [tr('frameRate'), typeof s2.fps === 'number' ? tr('fps', { fps: fmtFixed(s2.fps), target: fmtNum(num(s2.fps_limit ?? st.fps_limit ?? st.fps_target, 60), 0) }) : '–'],
    [tr('renderTime'), typeof s2.render_ms === 'number' ? `${fmtFixed(s2.render_ms, s2.render_ms < 10 ? 2 : 1)} ms` : '–'],
    [tr('leds'), typeof s2.leds === 'number' ? formatNumber(s2.leds) : '–'],
    [tr('devices'), typeof s2.devices === 'number' ? String(s2.devices) : '–'],
    [tr('runningFor'), status.value ? fmtUptime(serviceNow()) : '–'],
    [tr('version'), versionText(st)],
  ];
  return html`<dl class="settings-kv">${rows.map(([k, v]) => html`<dt>${k}</dt><dd>${v}</dd>`)}</dl>`;
}

function threadsTable() {
  const r = threads.value;
  if (!r) return html`<p class="settings-muted" role="status">${threadsNote()}</p>`;
  const list = /** @type {any[]} */ (Array.isArray(r.threads) ? r.threads : []);
  const shown = list.filter((t) => num(t.cpu_pct, 0) >= 0.01);
  const rest = list.length - shown.length;
  const cores = num(r.cores, 1);
  const cpu = num(r.cpu_pct, 0);
  return html`<dl class="settings-kv">
      <dt>${tr('cpu')}</dt><dd>${tr('ofOneCore', { pct: pct(cpu) })}${cores > 1 ? tr('ofAll', { pct: pct(cpu / cores), cores }) : ''}</dd>
      <dt>${tr('memory')}</dt><dd>${typeof r.memory_bytes === 'number' ? mb(r.memory_bytes) : '–'}</dd>
    </dl>
    <div class="settings-table-wrap"><table class="settings-table">
      <thead><tr><th scope="col">${tr('thread')}</th><th scope="col" class="num">${tr('threadCpu')}</th></tr></thead>
      <tbody>${shown.map((t) => html`<tr><td><code>${String(t.name)}</code>${t.threads > 1 ? ` × ${t.threads}` : ''}</td><td class="num">${pct(num(t.cpu_pct, 0))}</td></tr>`)}
        ${rest > 0 ? html`<tr><td class="settings-muted">${tr('otherName', { n: rest })}</td><td class="num settings-muted">${tr('under')}</td></tr>` : nothing}</tbody>
    </table></div>
    <p class="settings-muted">${tr('over', { s: fmtNum(num(r.window_s, 2), 1) })}</p>`;
}
