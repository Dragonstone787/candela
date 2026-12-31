// Games: the data sources behind the games. A data source is a built-in
// integration (War Thunder) or an adapter of the user's own: a file that teaches
// Candela a game's data. A game's page shows its own (`dataSourcePanel`); the
// library's ⋯ menu adds or imports one and says where the files live and how they
// work (`dataSourcesMenu`).

import { clone, enc, isObj, num } from '../lib/util.js';
import { fmtAgo } from '../lib/format.js';
import { diagnosticText } from '../lib/game-diagnostics.js';
import { ADAPTER_KINDS, newToken, pushUrlWithToken } from '../lib/adapters.js';
import { api, btn, busy, fill, h, icon, toast } from '../core.js';
import { confirmDialog, copyBtn, note, openMenu } from '../ui.js';
import { openDialog } from '../kit/dialog.js';
import '../kit/help.js';
import '../kit/layout.js';
import { onThisPc } from '../shell.js';
import { maskPrivate } from '../lib/private.js';
import { hidePrivate } from '../kit/secret.js';
import { adapterError, openAdapterEditor } from './adapter-editor.js';
import { openImportDialog, shareButton, shareText } from '../editors/share.js';
import { messages } from '../lib/i18n.js';

const tr = messages('games.adapters', {
  logOf: '{name} log',
  logLines: { one: 'Log ({n} line)', other: 'Log ({n} lines)' },
  unreadable: { one: '{n} file couldn’t be read:', other: '{n} files couldn’t be read:' },
  running: { one: '{n} data source running.', other: '{n} data sources running.' },
  never: 'never',
  howIntro: 'A data source turns what a game or tool publishes into signals (live values for bindings, named ',
  onlyHere: 'Only on the PC Candela runs on',
  openFailed: 'Couldn’t open {id}: {e}',
  askDelete: 'Delete “{name}”?',
  deleteText: 'This deletes {file} from the data sources folder, and Candela stops following the game. Reactions to its events stay in your profiles but won’t fire.',
  delete: 'Delete',
  deleted: 'Deleted {name}',
  deleteFailed: 'Couldn’t delete {id}: {e}',
  badJson: 'the file is not valid JSON',
  askToken: 'New push token for {name}?',
  tokenText: 'Candela refuses pushes with the old token from now on, so put the new one into the game’s configuration. Candela keeps the new token in the data source’s file.',
  makeToken: 'Make a new token',
  fixFirst: 'its file can’t be read now: fix it first',
  tokenMade: 'New push token made: copy it into the game’s configuration',
  noToken: 'No new token: {e}',
  making: 'Making…',
  log: 'Log',
  newToken: 'New token',
  newTokenTitle: 'Make a new token: the game then needs the new one',
  kind: 'Kind',
  file: 'File',
  lastData: 'Last data',
  restarts: 'Restarts',
  dataSource: 'Data source',
  pushAddress: 'Push address',
  copy: 'Copy',
  pushAddressCopied: 'Push address copied',
  pushToken: 'Push token',
  pushTokenCopied: 'Push token copied',
  pushHere: 'Point the game’s data output at this address: the token in it lets the pushes in. Or send the token as auth.token in the body.',
  pushThere: 'Point the game’s data output here, with the data source’s push token: it shows on the PC Candela runs on.',
  lastProblem: 'Last problem',
  nothingLogged: 'Nothing logged.',
  howDataSourcesWork: 'How data sources work',
  howRest: ') and events (moments that trigger reactions). Candela only uses what games publish themselves: local telemetry servers, game-state integration pushes, memory they share with other programs, log files and your own scripts. It never opens the game to read its memory and never injects anything.',
  howPoll: 'Fetches a local URL every few hundred milliseconds.',
  howPush: 'The game sends JSON to the push address shown on the game’s page (game-state integrations such as Counter-Strike 2).',
  howUdp: 'Receives JSON datagrams on a local port.',
  howBinary: 'Decodes binary datagrams by a layout of values, such as Forza’s Data Out, or several kinds of datagram, such as F1’s telemetry.',
  howMemory: 'Reads the values a game shares in memory for dashboards and voice chat, such as RaceRoom’s, by a layout of values.',
  howTcp: 'Connects to the game and reads the JSON messages it sends, such as Rocket League’s Stats API.',
  howPipboy: 'Connects to Fallout 4 as the Pip-Boy app of a phone does, and only listens.',
  howFile: 'Follows a log file the game writes, line by line, such as Elite Dangerous’s journal.',
  howScript: 'Runs your program and reads one JSON object per line from its output.',
  lineProtocol: 'The script line protocol',
  lineIntro: 'Write one JSON object per line to standard output:',
  lineRest: 'Any other JSON object goes through the data source’s signal and event rules. Lines that are not JSON, and everything written to standard error, appear in the log on the game’s page. A script that exits is started again after a growing delay, from 1 second up to a minute. UDP datagrams may use the same lines.',
  loading: 'Loading…',
  close: 'Close',
  readTheFilesAgain: 'Read the files again',
  readTitle: 'After changing files in the folder by hand',
  dataSourceFiles: 'Data source files',
  oneFile: 'One file for each game you added. ',
  aboutDataSources: 'About data sources',
  aboutSources: 'Every game Candela follows has a data source: built into Candela (War Thunder), or a file of your own. Each game’s page shows its data source, and edits it.',
  loadFailed: 'Couldn’t load the data sources: {message}',
  theFilesLiveIn: 'The files live in',
  copyPath: 'Copy path',
  folderPathCopied: 'Folder path copied',
  ownOff: 'Your own data sources are turned off, so only the built-in ones run. ',
  turnThemOnInSettings: 'Turn them on in Settings',
  candelaDoesntUseTheFolder: 'Candela doesn’t use the folder.',
  readFailed: 'Couldn’t read them again: {e}',
  reading: 'Reading…',
  addOwn: 'Add a game of your own…',
  addOwnDetail: 'For a game that publishes its data: you say where it comes from',
  importGame: 'Import a game…',
  importDetail: 'A data source file someone shared',
  filesMenu: 'Data source files…',
  filesDetail: 'Where they live, how they work, read them again',
});

const fileName = (p) => String(p || '').split(/[\\/]/).pop();

/** Why a control that writes files is off on another computer: the service refuses it there. */
export const onlyHere = () => tr('onlyHere');

/** What a new data source of the user's own starts with. */
const EMPTY = { id: '', name: '', type: 'http_poll', enabled: true, url: 'http://127.0.0.1:8080/', signals: [], events: [] };

/** The adapters listed now, for the editor's check of a taken id (the service checks again). */
async function listed() {
  try { return (await api.get('/api/adapters'))?.adapters || []; } catch { return []; }
}

/**
 * Opens the editor for a new data source of the user's own: from `definition` (a
 * template's), else empty. `onSaved(id)` runs once its file is written.
 * @param {{ definition?: any, onSaved?: (id: string) => void }} [o]
 */
export async function newDataSource({ definition = EMPTY, onSaved } = {}) {
  const def = clone(definition);
  openAdapterEditor({ id: def.id || '', definition: def, isNew: true, adapters: await listed(), onSaved: (id) => onSaved?.(id) });
}

/**
 * Opens the editor of the user's data source `a`, its entry of `GET /api/adapters`
 * (which has its push address). A file that isn't valid JSON opens as its text, to
 * be mended; one whose id is refused, as Candela has taken it since, under another,
 * and the old file goes once that is saved.
 * @param {any} a
 * @param {{ onSaved?: () => void }} [o]
 */
export async function editDataSource(a, { onSaved } = {}) {
  let r;
  try { r = await api.get(`/api/adapters/${enc(a.id)}`); } catch (e) { toast(tr('openFailed', { id: a.id, e: adapterError(e) }), { kind: 'error' }); return; }
  if (isObj(r?.definition) && String(a.error || '').includes('is reserved')) {
    const id = `my_${a.id}`;
    openAdapterEditor({
      id, definition: { ...r.definition, id }, isNew: true, adapters: await listed(),
      onSaved: async (saved) => {
        try { await api.del(`/api/adapters/${enc(a.id)}`); } catch (e) { toast(tr('deleteFailed', { id: a.id, e: adapterError(e) }), { kind: 'error' }); }
        location.hash = `#/games/${enc(saved)}`;
      },
    });
    return;
  }
  const push = a.push_url ? { token: a.push_token || null, url: new URL(a.push_url, location.origin).href } : undefined;
  openAdapterEditor({
    id: a.id, definition: isObj(r?.definition) ? r.definition : null, text: typeof r?.text === 'string' ? r.text : undefined,
    isNew: false, file: r?.file, push, adapters: [], onSaved: () => onSaved?.(),
  });
}

/**
 * Asks, then deletes the file of the user's data source `a`. Resolves to whether
 * it did.
 * @param {any} a
 */
export async function deleteDataSource(a) {
  const ok = await confirmDialog({
    title: tr('askDelete', { name: a.name || a.id }),
    message: tr('deleteText', { file: a.file ? fileName(a.file) : `${a.id}.json` }),
    confirm: tr('delete'),
  });
  if (!ok) return false;
  try {
    await api.del(`/api/adapters/${enc(a.id)}`);
    toast(tr('deleted', { name: a.name || a.id }), { kind: 'ok' });
    return true;
  } catch (e) {
    toast(tr('deleteFailed', { id: a.id, e: adapterError(e) }), { kind: 'error' });
    return false;
  }
}

/** The file of data source `id` for sharing: without its push token, which is this PC's own. */
async function shareFile(id) {
  const r = await api.get(`/api/adapters/${enc(id)}`);
  if (!isObj(r?.definition)) throw new Error(r?.error || tr('badJson'));
  const def = clone(r.definition);
  delete def.token;
  return { name: `${id}.json`, text: shareText(def) };
}

/** The Share button of the user's data source `id`: save or copy its file. */
export const shareDataSource = (id) => shareButton({ kind: 'adapter', file: () => shareFile(id), sm: false });

/**
 * A new push token for `a`, written into its file as `token`, which wins over the
 * one Candela made. The game's configuration needs the new one.
 */
async function newPushToken(a, button, onChanged) {
  const ok = await confirmDialog({
    title: tr('askToken', { name: a.name || a.id }),
    message: tr('tokenText'),
    confirm: tr('makeToken'), danger: false,
  });
  if (!ok) return;
  await busy(button, async () => {
    try {
      const r = await api.get(`/api/adapters/${enc(a.id)}`);
      const def = isObj(r?.definition) ? r.definition : null;
      if (!def) throw new Error(tr('fixFirst'));
      await api.put(`/api/adapters/${enc(a.id)}`, { ...def, token: newToken() });
      toast(tr('tokenMade'), { kind: 'ok', timeout: 6000 });
      onChanged();
    } catch (e) { toast(tr('noToken', { e: adapterError(e) }), { kind: 'error' }); }
  }, tr('making'));
}

/**
 * A game's data source for the side of its page: what kind it is, its file, the
 * address a game pushes to, when data last came, its last problem and its log.
 * `update(a)` takes the game's entry of `GET /api/adapters` (null hides the
 * panel). The panel is built anew only when what it shows apart from its live
 * state changes, so an open log or a selection survives the polls.
 * @param {{ onChanged: () => void }} o  After a new push token.
 */
export function dataSourcePanel({ onChanged }) {
  const el = h('section', { class: 'panel ds-panel' });
  el.hidden = true;
  let key = '';
  /** The log drawn last. */
  let logged = '';
  /** @type {{ lastData: HTMLElement, restarts: HTMLElement | null, problem: HTMLElement, logPre: HTMLElement, logSum: HTMLElement } | null} */
  let parts = null;

  function build(a) {
    const lastData = h('span');
    const restarts = a.kind === 'script' ? h('span') : null;
    const problem = h('div', { class: 'stack' });
    const logPre = h('pre', { class: 'log', tabindex: '0', 'aria-label': tr('logOf', { name: a.name || a.id }) });
    const logSum = h('span', {}, tr('log'));
    const pushUrl = a.push_url ? new URL(a.push_url, location.origin).href : null;
    const token = typeof a.push_token === 'string' && a.push_token ? a.push_token : null;
    const fullUrl = pushUrl ? pushUrlWithToken(pushUrl, token) : null;
    const here = onThisPc();
    const tokenBtn = token && !a.builtin
      ? btn(tr('newToken'), (e) => newPushToken(a, /** @type {HTMLButtonElement} */ (e.currentTarget), onChanged), { sm: true, ghost: true, icon: 'refresh', disabled: !here, title: here ? tr('newTokenTitle') : onlyHere() })
      : null;
    const rows = [
      [tr('kind'), ADAPTER_KINDS[a.kind] || a.kind || '—'],
      a.file ? [tr('file'), h('code', { title: maskPrivate(a.file) }, fileName(a.file))] : null,
      [tr('lastData'), lastData],
      restarts ? [tr('restarts'), restarts] : null,
    ].filter(Boolean);
    fill(el,
      h('div', { class: 'panel-head' }, h('h2', {}, tr('dataSource'))),
      h('div', { class: 'panel-body stack' },
        h('dl', { class: 'ggame-facts' }, rows.flatMap(([k, v]) => [h('dt', {}, k), h('dd', {}, v)])),
        problem,
        pushUrl ? h('div', { class: 'stack ds-push' },
          h('h3', { class: 'sec-title' }, tr('pushAddress')),
          h('div', { class: 'push-url' }, hidePrivate(h('code', {}, fullUrl), [token]), copyBtn(fullUrl, tr('copy'), tr('pushAddressCopied'))),
          token ? h('div', { class: 'push-url' }, h('span', { class: 'muted' }, tr('pushToken')), h('code', { class: 'ad-token' }, h('cd-secret', { label: tr('pushToken'), value: token })), copyBtn(token, tr('copy'), tr('pushTokenCopied')), tokenBtn) : null,
          h('p', { class: 'help' }, token
            ? tr('pushHere')
            : tr('pushThere'))) : null,
        h('details', { class: 'more' }, h('summary', {}, icon('chev'), logSum), h('div', { class: 'more-body' }, logPre))));
    return { lastData, restarts, problem, logPre, logSum };
  }

  /** @param {any} a */
  function update(a) {
    el.hidden = !a;
    if (!a) return;
    const k = JSON.stringify([a.id, a.name, a.kind, a.builtin, a.file, a.push_url, a.push_token]);
    if (k !== key || !parts) { key = k; logged = ''; parts = build(a); }
    const dg = a.diagnostics || {};
    parts.lastData.textContent = typeof dg.last_data_age_s === 'number' ? fmtAgo(dg.last_data_age_s) : tr('never');
    if (parts.restarts) parts.restarts.textContent = String(num(dg.restarts));
    fill(parts.problem, dg.last_error
      ? note([h('strong', {}, tr('lastProblem')), h('span', {}, diagnosticText(String(dg.last_error)))], a.status?.running || a.kind === 'script' || num(dg.restarts) > 0 ? 'warn' : '')
      : null);
    const log = Array.isArray(dg.log) ? dg.log : [];
    parts.logSum.textContent = tr('logLines', { n: log.length });
    const pre = parts.logPre;
    const atBottom = pre.scrollTop + pre.clientHeight >= pre.scrollHeight - 4;
    const text = log.length ? log.join('\n') : tr('nothingLogged');
    if (logged !== text) {
      logged = text;
      pre.textContent = text;
      hidePrivate(pre, [a.push_token]);
      if (atBottom) pre.scrollTop = pre.scrollHeight;
    }
  }
  return { el, update };
}

/* ─── The library's ⋯ menu ─── */

/** How data sources work: the kinds, and the line protocol of scripts. */
function protocolHelp() {
  return h('section', { class: 'stack proto' },
    h('details', { class: 'more' }, h('summary', {}, icon('chev'), tr('howDataSourcesWork')), h('div', { class: 'more-body stack' },
    h('p', { class: 'help' }, tr('howIntro'), h('code', {}, 'id.name'), tr('howRest')),
    h('dl', { class: 'kv' },
      h('dt', {}, h('code', {}, 'http_poll')), h('dd', {}, tr('howPoll')),
      h('dt', {}, h('code', {}, 'http_push')), h('dd', {}, tr('howPush')),
      h('dt', {}, h('code', {}, 'udp_json')), h('dd', {}, tr('howUdp')),
      h('dt', {}, h('code', {}, 'udp_binary')), h('dd', {}, tr('howBinary')),
      h('dt', {}, h('code', {}, 'shared_memory')), h('dd', {}, tr('howMemory')),
      h('dt', {}, h('code', {}, 'tcp_json')), h('dd', {}, tr('howTcp')),
      h('dt', {}, h('code', {}, 'pipboy')), h('dd', {}, tr('howPipboy')),
      h('dt', {}, h('code', {}, 'file')), h('dd', {}, tr('howFile')),
      h('dt', {}, h('code', {}, 'script')), h('dd', {}, tr('howScript'))))),
    h('details', { class: 'more' }, h('summary', {}, icon('chev'), tr('lineProtocol')),
      h('div', { class: 'more-body' },
        h('p', { class: 'help' }, tr('lineIntro')),
        h('pre', {}, '{"signal": "rpm", "value": 5400}\n{"signals": {"rpm": 5400, "gear": 3}}\n{"event": "kill", "value": 1.0, "text": "Destroyed a Tiger II"}\n{"status": {"in_match": true, "detail": "Tiger II"}}'),
        h('p', { class: 'help' }, tr('lineRest')))));
}

/**
 * Where the data source files live, the ones that didn't load, reading them again
 * after changing them by hand, and how they work. `onChanged` runs after a reload.
 */
function openFilesDialog(onChanged) {
  const life = new AbortController();
  const here = onThisPc();
  const folder = h('div', { class: 'stack' }, h('p', { class: 'help' }, tr('loading')));
  const msgs = h('div', { class: 'stack ad-msgs', 'aria-live': 'polite' });
  const close = btn(tr('close'), () => dlg.close());
  close.setAttribute('autofocus', '');
  const reloadBtn = btn(tr('readTheFilesAgain'), () => reload(), { icon: 'refresh', disabled: !here, title: here ? tr('readTitle') : onlyHere() });
  const dlg = openDialog({
    heading: tr('dataSourceFiles'),
    size: 'm',
    tall: true,
    body: h('cd-stack', { gap: 'l' },
      h('p', { class: 'dlg-text' }, tr('oneFile'), h('cd-help', { label: tr('aboutDataSources'), text: tr('aboutSources') })),
      folder, msgs, protocolHelp()),
    footer: [reloadBtn, close],
    onClose: () => life.abort(),
  });

  async function refresh() {
    let d;
    try { d = await api.get('/api/adapters'); } catch (e) { fill(folder, note(tr('loadFailed', { message: e.message }), 'bad')); return; }
    if (life.signal.aborted) return;
    const broken = (Array.isArray(d?.adapters) ? d.adapters : []).filter((a) => isObj(a) && a.error);
    fill(folder,
      d?.dir ? h('div', { class: 'folder' }, icon('folder'), h('span', { class: 'muted' }, tr('theFilesLiveIn')), hidePrivate(h('code', {}, d.dir)), copyBtn(d.dir, tr('copyPath'), tr('folderPathCopied'))) : null,
      d?.enabled === false ? note(h('span', {}, tr('ownOff'), h('a', { href: '#/settings/expert/adapters' }, tr('turnThemOnInSettings')), '.'), 'warn') : null,
      d?.dir_error ? note([h('strong', {}, tr('candelaDoesntUseTheFolder')), h('span', {}, String(d.dir_error))], 'bad') : null,
      broken.length ? note([
        h('strong', {}, tr('unreadable', { n: broken.length })),
        h('ul', {}, broken.map((a) => h('li', {}, h('a', { href: `#/games/${enc(a.id)}`, onclick: () => dlg.close() }, a.file ? fileName(a.file) : a.id), ': ', String(a.error)))),
      ], 'bad') : null);
  }

  async function reload() {
    await busy(reloadBtn, async () => {
      try {
        const r = await api.post('/api/adapters/reload');
        const errors = Array.isArray(r?.errors) ? r.errors : [];
        fill(msgs, note([h('strong', {}, tr('running', { n: num(r?.adapters) })), errors.length ? h('ul', {}, errors.map((e) => h('li', {}, String(e)))) : null], errors.length ? 'warn' : 'ok'));
        onChanged();
        await refresh();
      } catch (e) { toast(tr('readFailed', { e: adapterError(e) }), { kind: 'error' }); }
    }, tr('reading'));
  }

  refresh();
}

/**
 * The library's ⋯ menu: a game of one's own, a game someone shared, and the data
 * source files, then the page's `more` items. `onAdded(id)` runs after a game is
 * added (with its id when known) or the files are read again.
 * @param {HTMLElement} anchor
 * @param {{ onAdded: (id?: string) => void, more?: any[] }} o
 */
export function dataSourcesMenu(anchor, { onAdded, more = [] }) {
  const here = onThisPc();
  openMenu(anchor, [
    { label: tr('addOwn'), detail: here ? tr('addOwnDetail') : onlyHere(), icon: 'plus', disabled: !here, onSelect: () => newDataSource({ onSaved: (id) => onAdded(id) }) },
    { label: tr('importGame'), detail: here ? tr('importDetail') : onlyHere(), icon: 'download', disabled: !here, onSelect: () => openImportDialog({ kinds: ['adapter'], onSaved: (r) => onAdded(typeof r?.item?.id === 'string' ? r.item.id : undefined) }) },
    { label: tr('filesMenu'), detail: tr('filesDetail'), icon: 'folder', onSelect: () => openFilesDialog(() => onAdded()) },
    ...more,
  ], { align: 'end' });
}
