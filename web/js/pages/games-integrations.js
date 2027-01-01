// @ts-check
// Games page: the "Game lighting" menu, the makers' lighting SDKs through which
// games and apps light the PC themselves (Razer Chroma, Corsair iCUE, Logitech G,
// SteelSeries GameSense, ASUS Aura, Alienware LightFX), each with its switch and its state, in the order that
// decides when a game speaks several (drag a grip, or the arrow keys on it). Its
// dialog has the apps that sent lighting, what belongs to each source (Candela's
// libraries for games, what listens) and a test. Everything saves at once.
// lib/game-lighting.js reads `GET /api/chroma`.

import { CdElement, icon } from '../base/element.js';
import { html, live, nothing, repeat, signal } from '../base/lit.js';
import { api, LONG_TIMEOUT, reportError, store, toast } from '../core.js';
import { poll } from '../ui.js';
import { askForAdmin, canElevate, notAdminText } from '../admin.js';
import { onThisPc } from '../shell.js';
import { isObj, uid } from '../lib/util.js';
import { formatList, formatNumber, messages } from '../lib/i18n.js';
import { appSource, appsOf, filesOf, isOn, isOurs, moved, SOURCES, sourcesInOrder, sourceState } from '../lib/game-lighting.js';
import { confirmDialog, openDialog } from '../kit/dialog.js';
import '../kit/button.js';
import '../kit/card.js';
import '../kit/display.js';
import '../kit/help.js';
import '../kit/popover.js';
import '../kit/switch.js';

/** The words it shows, in one place for translations. */
const t = messages('games.integrations', {
  title: 'Game lighting',
  // The button.
  buttonOn: 'Lighting from games and apps: {names}',
  buttonOff: 'Lighting from games and apps: off',
  // The menu.
  heading: 'Lighting from games and apps',
  about: 'About lighting from games',
  menuHelp: 'Games made for these systems light every device Candela drives, without the maker’s program. When one game speaks several of them, the one higher in this list shows: drag its grip, or use the up and down arrow keys on it.',
  loading: 'Loading…',
  missing: 'Not in this version of the service',
  loadFailed: 'Couldn’t load the state: {why}',
  notHere: 'Only the PC Candela runs on can change these.',
  switchOf: '{name}: lighting from its games',
  grip: 'Move {name}, {n} of {count}',
  gripTitle: 'Drag, or use the up and down arrow keys',
  movedTo: '{name} is {n} of {count} now',
  orderFailed: 'Couldn’t change the order',
  switchFailed: 'Couldn’t change it',
  details: 'Apps, libraries and test…',
  // What a source is in.
  off: 'Off',
  on: 'On',
  showing: 'Showing {app}',
  maker: '{program} is running',
  problem: 'Problem',
  windows: 'Windows only',
  foreign: 'Other library',
  library: 'Needs its library',
  partial: 'On, without library',
  // The dialog: the apps.
  close: 'Close',
  apps: 'Apps',
  appsHelp: 'Games and apps that sent lighting since Candela started. The one whose window is in front shows; otherwise the one that sent lighting last. A background app (a wallpaper or music visualizer) can take over the lighting too: block it here.',
  received: { one: '{count} message received', other: '{count} messages received' },
  noApps: 'None yet',
  test: 'Test',
  restApi: 'REST API',
  showingNow: 'Showing now',
  blocked: 'Blocked',
  block: 'Block',
  unblock: 'Unblock',
  blockName: 'Block {name}',
  unblockName: 'Unblock {name}',
  isBlocked: '{name} is blocked',
  isUnblocked: '{name} may light your devices again',
  keyboard: 'Keyboard',
  mouse: 'Mouse',
  headset: 'Headset',
  mousepad: 'Mousepad',
  keypad: 'Keypad',
  chroma_link: 'Chroma Link',
  // The dialog: each source.
  razerHelp: 'Most games look for Razer’s Chroma library (RzChromaSDK64.dll) by name. Candela’s stand-in sends their lighting here. It works with games that load the library directly (often older ones, and studios’ own integrations); games made with Razer’s own helper (most since 2019) check for Razer’s signature and stay dark. Apps that use Razer’s REST API need no library.',
  razerHelpOne: 'To try it with a single game instead, copy candela-chroma64.dll from Candela’s folder into the game’s folder as RzChromaSDK64.dll (candela-chroma32.dll as RzChromaSDK.dll for 32-bit games).',
  logitechHelp: 'Games find Logitech’s library through an entry in Windows’ registry. Installing puts Candela’s library there, and removing it puts back what was there before. Games whose built-in loader insists on Logitech’s signature may stay dark. Experimental: not proven with real games yet.',
  lightfxHelp: 'Mostly older games (about 2009 to 2017) load Alienware’s LightFX.dll by name and light zones, not single keys. Alienware’s own library, where it is installed, is left alone. Experimental: not proven with real games yet.',
  corsairHelp: 'Candela answers these games in iCUE’s place, so nothing is installed and nothing of Candela’s runs inside them. Some games, such as Far Cry 6, send no colours and only say what happens in them. Candela shows its own lighting for that, so it looks different from iCUE’s. Corsair’s newest SDK (version 4) is not covered. Experimental: not proven with real games yet.',
  corsairNeeds: 'Works while iCUE is closed, with games made for Corsair’s older SDKs.',
  steelseriesHelp: 'Candela answers these games in the place of SteelSeries GG, so nothing is installed and nothing of Candela’s runs inside them. Many of them leave the colours to you and only say what happens, for example that your health is at 40. Candela then shows bars on the keyboard for health and ammunition, and its own lighting for the rest. Experimental: not proven with real games yet.',
  steelseriesNeeds: 'Works while SteelSeries GG is closed.',
  asusHelp: 'Candela answers these games in the place of ASUS’ GameSDK service, which comes with Armoury Crate, so nothing is installed and nothing of Candela’s runs inside them. Some send colours, others only say what happens, for example that it’s snowing. Candela shows its own lighting for that. Experimental: not proven with real games yet.',
  asusNeeds: 'Works while ASUS’ GameSDK service isn’t running.',
  rest: 'REST API',
  receiver: 'Receiver',
  connection: 'Connection',
  games: 'Connected games',
  listening: 'Listening',
  listeningOn: 'Listening on {where}',
  notListening: 'Not listening',
  windowsOnly: 'The library is for Windows games: not used here.',
  file64: 'Library, 64-bit games',
  file32: 'Library, 32-bit games',
  fileMissing: 'Not installed',
  fileInstalled: 'Installed',
  fileOutdated: 'Installed, from another Candela version',
  fileForeign: 'Another program’s library; left alone',
  fileForeignRazer: 'Another program’s library (Razer Synapse?); left alone',
  fileForeignLightfx: 'Alienware’s own library; left alone',
  fileUnreadable: 'There, but can’t be read',
  sourceMissing: 'Missing from Candela’s folder',
  sourceChanged: 'The file in Candela’s folder isn’t the one this version was built with: install Candela again',
  sourceNotBuilt: 'Not part of this build',
  entry64: 'Found by 64-bit games',
  entry32: 'Found by 32-bit games',
  entryMissing: 'No library',
  entryOurs: 'Candela’s library',
  entryForeign: 'Another program’s entry',
  entryUnreadable: 'Can’t be read',
  entryBefore: 'Logitech’s own software was registered here before; removing puts it back.',
  install: 'Install',
  installName: 'Install the library for {name}',
  update: 'Update',
  updateName: 'Update the library for {name}',
  remove: 'Remove',
  removeName: 'Remove the library for {name}',
  installTitle: 'Install the library for {name}?',
  installRazer: 'Candela puts its stand-in for Razer’s Chroma library into Windows’ system folder. Games that support Razer Chroma load it and send it their lighting, so it runs inside them. Some anti-cheat systems refuse unsigned libraries: such a game may then run without lighting or not start until you remove the library here. Games that use Razer’s own helper (most made since 2019) only accept Razer’s signed library and stay dark.',
  installLogitech: 'Candela puts its library into Windows’ system folders and registers it where games look for Logitech’s, so it runs inside them. Some anti-cheat systems refuse unsigned libraries: such a game may then run without lighting or not start until you remove the library here. Logitech’s own software gets no lighting from games while it is installed.',
  installLightfx: 'Candela puts its LightFX.dll into Windows’ system folders. Games that support Alienware’s lighting load it and send it their lighting, so it runs inside them. Some anti-cheat systems refuse unsigned libraries: such a game may then run without lighting or not start until you remove the library here.',
  done: 'Done',
  installFailed: 'Couldn’t install the library',
  removeFailed: 'Couldn’t remove the library',
  needsAdmin: 'Needs administrator rights',
  adminText: 'Installing and removing libraries needs administrator rights.',
  adminAbout: 'About administrator rights',
  adminHelp: 'The files go into Windows’ system folders. Run with administrator rights sets Candela up to start with Windows that way (Windows asks once).',
  runAdmin: 'Run with administrator rights',
  waiting: 'Waiting for Windows…',
  restarts: 'Candela restarts with administrator rights; this page reconnects by itself',
  adminFailed: 'Couldn’t restart with administrator rights',
  // The test.
  showTest: 'Show the test pattern',
  testAbout: 'About the test pattern',
  testHelp: 'Shows a rainbow keyboard with W, A, S and D in white, a red mouse logo and purple everywhere else for 8 seconds, as a game would.',
  testDevices: 'Every device whose “Game effects” switch is on takes part (Devices → a device → Settings). Keys light by name, mice by position, and everything else (fans, RAM, the board, the GPU) in the game’s main colour.',
  testShown: { one: 'Test pattern for {n} second', other: 'Test pattern for {n} seconds' },
  testFailed: 'Couldn’t show the test pattern',
});

/* ─── The state, shared by the button, the menu and the dialog ─── */

/** `GET /api/chroma`, null until it has answered. */
const status = signal(/** @type {any} */ (null));
/** Why it couldn't be read, '' when it was. */
const failed = signal('');
/** Changes not saved yet, and how many there were: an answer from before one is old. */
let saving = 0;
let changes = 0;
/** Changes are sent one after the other, so the last one made wins. @type {Promise<unknown>} */
let queue = Promise.resolve();

async function load() {
  // An answer read between two changes may come after the second is saved: the last save reads again.
  if (saving) return;
  const at = changes;
  try {
    const r = await api.get('/api/chroma');
    if (saving || at !== changes || !isObj(r)) return;
    status.value = r;
    failed.value = '';
  } catch (e) {
    const err = /** @type {any} */ (e);
    failed.value = err.missing ? t('missing') : t('loadFailed', { why: err.message });
  }
}

/**
 * Shows `next` at once and saves `games` (a merge patch of the settings' games).
 * Resolves to whether it was saved; if not, the state is read again.
 * @param {any} next @param {any} games @param {string} what  Says what failed.
 */
async function save(next, games, what) {
  saving++;
  changes++;
  status.value = next;
  const sent = queue.then(() => api.patch('/api/settings', { games }));
  queue = sent.catch(() => {});
  let ok = true;
  try { await sent; } catch (e) { ok = false; reportError(e, what); }
  saving--;
  load();
  return ok;
}

/** Switches a source on or off. @param {{ id: string, setting: string }} s @param {boolean} on */
function switchSource(s, on) {
  const r = status.value;
  const next = { ...r, ...(s.id === 'razer' ? { enabled: on } : {}) };
  if (isObj(r.sources)) next.sources = { ...r.sources, [s.id]: { ...r.sources[s.id], enabled: on } };
  return save(next, { [s.setting]: { enabled: on } }, t('switchFailed'));
}

/** Moves the source at `from` to `to`: whether that changed the order. @param {number} from @param {number} to */
function moveSource(from, to) {
  const order = sourcesInOrder(status.value).map((s) => s.id);
  const next = moved(order, from, to);
  if (next === order) return false;
  save({ ...status.value, order: next }, { lighting: { order: next } }, t('orderFailed'));
  return true;
}

/** @param {string} a @param {string} b */
const same = (a, b) => a.trim().toLowerCase() === b.trim().toLowerCase();
/** The blocked apps, by name. @returns {string[]} */
const blockedApps = () => (Array.isArray(status.value?.blocked) ? status.value.blocked.filter((/** @type {unknown} */ b) => typeof b === 'string') : []);

/** Blocks an app, or lets it light the devices again. @param {string} name @param {boolean} on */
async function setBlocked(name, on) {
  const blocked = blockedApps().filter((b) => !same(b, name));
  if (on) blocked.push(name);
  if (await save({ ...status.value, blocked }, { chroma: { blocked } }, t('switchFailed'))) {
    toast(on ? t('isBlocked', { name }) : t('isUnblocked', { name }), { kind: 'ok', timeout: 2500 });
  }
}

/** The badge's colour for a source's state; none for a plain one. */
const TONE = /** @type {Record<string, string>} */ ({ on: 'ok', showing: 'ok', maker: 'warn', problem: 'bad', foreign: 'warn', library: 'warn', partial: 'warn' });

/** A source's state in a badge. @param {any} r @param {string} id */
function stateBadge(r, id) {
  const { state, app, program } = sourceState(r, id);
  const text = t(state, { app, program });
  return html`<cd-badge class="gl-badge" tone=${TONE[state] ?? ''} data-state=${state} title=${text}><span>${text}</span></cd-badge>`;
}

/** A source's switch. @param {any} r @param {(typeof SOURCES)[number]} s */
const sourceSwitch = (r, s) => html`<cd-switch hide-label label=${t('switchOf', { name: s.name })} ?disabled=${!onThisPc()}
  ?checked=${live(isOn(r, s.id))} @change=${(/** @type {any} */ e) => switchSource(s, e.currentTarget.checked)}></cd-switch>`;

/** What shows before the first answer, or instead of one. */
const waiting = () => html`<p class="gl-wait">${failed.value || t('loading')}</p>`;

/* ─── The menu ─── */

class CdGameLightingMenu extends CdElement {
  static properties = {
    _dragging: { state: true },
    _dropAt: { state: true },
    _said: { state: true },
  };

  #moveHelp = uid('gl-move');

  constructor() {
    super();
    /** The id of the source being dragged, '' none, and where it would go. */
    this._dragging = '';
    this._dropAt = -1;
    /** Said to screen readers: where a source moved. */
    this._said = '';
  }

  connectedCallback() {
    super.connectedCallback();
    poll(load, 2000, this.life);
  }

  /** @param {string} id @param {number} from @param {number} to */
  async move(id, from, to) {
    const list = sourcesInOrder(status.value);
    if (!moveSource(from, to)) return;
    this._said = t('movedTo', { name: list[from].name, n: to + 1, count: list.length });
    await this.updateComplete;
    // The row moved in the page, which drops the focus: the keys go on moving it.
    /** @type {HTMLElement | null} */ (this.querySelector(`[data-source="${id}"] .gl-grip`))?.focus();
  }

  /**
   * Drags a source by its grip: the rows show where it would go, it moves on release.
   * @param {PointerEvent} ev @param {string} id
   */
  drag(ev, id) {
    if (ev.button !== 0) return;
    ev.preventDefault();
    /** @type {HTMLElement} */ (ev.currentTarget).focus({ preventScroll: true });
    const startY = ev.clientY;
    const life = new AbortController();
    const signal = AbortSignal.any([life.signal, this.life]);
    window.addEventListener('pointermove', (e) => {
      if (e.pointerId !== ev.pointerId || (!this._dragging && Math.abs(e.clientY - startY) < 4)) return;
      e.preventDefault();
      this._dragging = id;
      const rows = [...this.querySelectorAll('.gl-row[data-source]')];
      const at = rows.findIndex((x) => { const b = x.getBoundingClientRect(); return e.clientY < b.top + b.height / 2; });
      this._dropAt = at < 0 ? rows.length : at;
    }, { signal });
    const end = (/** @type {PointerEvent} */ e, cancelled = false) => {
      if (e.pointerId !== ev.pointerId) return;
      life.abort();
      const drop = this._dropAt;
      const dragged = !!this._dragging;
      this._dragging = '';
      this._dropAt = -1;
      const from = sourcesInOrder(status.value).findIndex((s) => s.id === id);
      if (dragged && !cancelled && from >= 0) this.move(id, from, drop > from ? drop - 1 : drop);
    };
    window.addEventListener('pointerup', (e) => end(e), { signal });
    window.addEventListener('pointercancel', (e) => end(e, true), { signal });
  }

  /** @param {any} r @param {(typeof SOURCES)[number]} s @param {number} i @param {number} count */
  row(r, s, i, count) {
    const drop = !this._dragging ? '' : this._dropAt === i ? 'drop-before' : this._dropAt === count && i === count - 1 ? 'drop-after' : '';
    return html`<li class=${['gl-row', drop, this._dragging === s.id && 'is-drag'].filter(Boolean).join(' ')} data-source=${s.id}>
      <button type="button" class="icon-btn sm gl-grip" ?disabled=${!onThisPc() || count < 2} aria-label=${t('grip', { name: s.name, n: i + 1, count })}
        aria-describedby=${this.#moveHelp} title=${t('gripTitle')}
        @pointerdown=${(/** @type {PointerEvent} */ e) => this.drag(e, s.id)}
        @keydown=${(/** @type {KeyboardEvent} */ e) => {
          const d = e.key === 'ArrowUp' ? -1 : e.key === 'ArrowDown' ? 1 : 0;
          if (!d || e.altKey || e.ctrlKey || e.metaKey) return;
          e.preventDefault();
          this.move(s.id, i, i + d);
        }}>${icon('grip')}</button>
      <span class="gl-name">${s.name}</span>
      ${stateBadge(r, s.id)}
      ${sourceSwitch(r, s)}
    </li>`;
  }

  render() {
    const r = status.value;
    const list = r ? sourcesInOrder(r) : [];
    return html`<div class="gl-head"><strong>${t('heading')}</strong><cd-help label=${t('about')} .text=${t('menuHelp')}></cd-help></div>
      ${onThisPc() ? nothing : html`<cd-note text=${t('notHere')}></cd-note>`}
      ${r && !failed.value ? html`<ul class="gl-rows">
          ${repeat(list, (s) => s.id, (s, i) => this.row(r, s, i, list.length))}
        </ul>
        <div class="gl-foot"><cd-button small ghost label=${t('details')} @click=${() => this.dispatchEvent(new Event('details', { bubbles: true }))}></cd-button></div>`
        : waiting()}
      <p class="vh" id=${this.#moveHelp}>${t('gripTitle')}</p>
      <p class="vh" role="status">${this._said}</p>`;
  }
}
customElements.define('cd-game-lighting-menu', CdGameLightingMenu);

/* ─── The dialog ─── */

const FILE_STATE = /** @type {const} */ ({ missing: 'fileMissing', installed: 'fileInstalled', outdated: 'fileOutdated', foreign: 'fileForeign', unreadable: 'fileUnreadable' });
const ENTRY_STATE = /** @type {const} */ ({ missing: 'entryMissing', ours: 'entryOurs', foreign: 'entryForeign', unreadable: 'entryUnreadable' });
/** Why a library file next to candela.exe can't be installed. */
const NOT_SHIPPED = /** @type {const} */ ({ missing: 'sourceMissing', changed: 'sourceChanged', not_built: 'sourceNotBuilt' });
const DEVICES = new Set(['keyboard', 'mouse', 'headset', 'mousepad', 'keypad', 'chroma_link']);

/** A label and what it says; `title` more on it (a path), `sub` a second line. @param {string} label @param {unknown} value @param {{ title?: string | null, sub?: string, tone?: string }} [more] */
const fact = (label, value, { title, sub, tone } = {}) => html`<dt>${label}</dt>
  <dd title=${title || nothing}><span class=${tone ? `gl-${tone}` : nothing}>${value}</span>${sub ? html`<span class="gl-sub">${sub}</span>` : nothing}</dd>`;

/** What listens: on, why not, or not. @param {string} label @param {any} ep @param {string} [where] */
const endpoint = (label, ep, where) => fact(label,
  ep?.listening ? (where ? t('listeningOn', { where }) : t('listening')) : ep?.error || t('notListening'), { tone: ep?.error && !ep.listening ? 'bad' : '' });

/** Installs or removes a source's library. @param {any} button @param {(typeof SOURCES)[number]} s @param {'install' | 'remove'} action */
async function changeLibrary(button, s, action) {
  if (action === 'install' && !(await confirmDialog({
    heading: t('installTitle', { name: s.name }),
    message: s.id === 'razer' ? t('installRazer') : s.id === 'logitech' ? t('installLogitech') : t('installLightfx'),
    confirm: t('install'),
    danger: false,
  }))) return;
  await button.run(async () => {
    try {
      const res = await api.post('/api/chroma/library', { action, source: s.id }, { timeout: LONG_TIMEOUT });
      const notes = Array.isArray(res?.notes) ? res.notes : [];
      toast(notes.join('\n') || t('done'), { kind: 'ok', timeout: 8000 });
    } catch (e) { reportError(e, action === 'install' ? t('installFailed') : t('removeFailed')); }
    await load();
  });
}

class CdGameLightingDetails extends CdElement {
  connectedCallback() {
    super.connectedCallback();
    poll(load, 2000, this.life);
  }

  /** An app that sent lighting. @param {any} a */
  appRow(a) {
    const isTest = a.kind === 'test';
    const off = !isTest && blockedApps().some((b) => same(b, a.name));
    const devices = Array.isArray(a.devices) ? a.devices : [];
    return html`<li class="gl-app"><div>
      <strong>${a.name}</strong>
      ${a.exe && a.exe !== a.name ? html`<span class="gl-sub">${a.exe}</span>` : nothing}
      <span class="chip-sm" data-part="source">${isTest ? t('test') : appSource(a)?.name ?? a.source}</span>
      ${a.kind === 'rest' ? html`<span class="chip-sm">${t('restApi')}</span>` : nothing}
      ${devices.map((/** @type {any} */ d) => html`<span class="chip-sm">${DEVICES.has(d) ? t(d) : d}</span>`)}
      ${a.active ? html`<cd-badge tone="ok" icon="check">${t('showingNow')}</cd-badge>` : nothing}
      ${off ? html`<cd-badge>${t('blocked')}</cd-badge>` : nothing}</div>
      ${isTest ? nothing : this.blockButton(a.name, off)}
    </li>`;
  }

  /** @param {string} name @param {boolean} off */
  blockButton(name, off) {
    return onThisPc() ? html`<cd-button small label=${off ? t('unblock') : t('block')} full-label=${off ? t('unblockName', { name }) : t('blockName', { name })}
      @click=${() => setBlocked(name, !off)}></cd-button>` : nothing;
  }

  /** The apps that sent lighting, and the blocked ones that didn't. @param {any} r */
  apps(r) {
    const all = Array.isArray(r.apps) ? r.apps.filter(isObj) : [];
    const gone = blockedApps().filter((b) => !appsOf(r).some((a) => same(a.name, b)));
    const n = r.library?.datagrams || 0;
    return html`<cd-card level="3" heading=${t('apps')} help=${t('appsHelp')} hint=${n ? t('received', { n, count: formatNumber(n) }) : ''} data-part="apps">
      ${all.length || gone.length ? html`<ul class="gl-apps">
        ${repeat(all, (a) => a.id, (a) => this.appRow(a))}
        ${gone.map((name) => html`<li class="gl-app"><div><strong>${name}</strong><cd-badge>${t('blocked')}</cd-badge></div>${this.blockButton(name, true)}</li>`)}
      </ul>` : html`<p class="gl-wait">${t('noApps')}</p>`}
    </cd-card>`;
  }

  /** A source's library: each file, Logitech's entries in the registry, and the buttons. @param {any} r @param {(typeof SOURCES)[number]} s */
  library(r, s) {
    const files = filesOf(r, s.id);
    if (!files.some((f) => f.path)) return { facts: nothing, more: html`<p class="gl-wait">${t('windowsOnly')}</p>` };
    const entries = s.id === 'logitech' && Array.isArray(r.sources.logitech.registry) ? r.sources.logitech.registry.filter(isObj) : [];
    const words = (/** @type {any} */ f) => (f.state !== 'foreign' ? t(FILE_STATE[/** @type {'missing'} */ (f.state)] ?? f.state)
      : s.id === 'razer' ? t('fileForeignRazer') : s.id === 'lightfx' ? t('fileForeignLightfx') : t('fileForeign'));
    const facts = html`${files.map((f) => fact(f.bits === 'x86' ? t('file32') : t('file64'), words(f), {
      title: f.path, sub: f.shipped ? '' : t(NOT_SHIPPED[/** @type {'missing'} */ (f.source)] ?? 'sourceNotBuilt'),
    }))}${entries.map((/** @type {any} */ e) => fact(e.bits === 'x86' ? t('entry32') : t('entry64'), t(ENTRY_STATE[/** @type {'ours'} */ (e.state)] ?? e.state), { title: e.path }))}`;
    const before = entries.filter((/** @type {any} */ e) => e.before).map((/** @type {any} */ e) => e.before);
    const admin = store.status?.admin === true;
    const locked = !onThisPc() || !admin;
    const old = files.some((f) => f.state === 'outdated');
    // Something to install: a file that isn't this version's, or an entry that isn't Candela's.
    const todo = files.some((f) => f.shipped && f.state !== 'foreign' && (f.state !== 'installed'
      || entries.some((/** @type {any} */ e) => e.bits === f.bits && e.state !== 'ours')));
    const button = (/** @type {'install' | 'remove'} */ action, /** @type {string} */ label, /** @type {string} */ full, /** @type {string} */ glyph, /** @type {boolean} */ can) => html`<cd-button small
      icon=${glyph} label=${label} full-label=${full} ?disabled=${locked || !can} title=${admin ? nothing : t('needsAdmin')} data-action=${action}
      @click=${(/** @type {any} */ e) => changeLibrary(e.currentTarget, s, action)}></cd-button>`;
    const more = html`${before.length ? html`<p class="gl-sub" title=${[...new Set(before)].join('\n')}>${t('entryBefore')}</p>` : nothing}
      <div class="gl-buttons">
        ${button('install', old ? t('update') : t('install'), t(old ? 'updateName' : 'installName', { name: s.name }), 'upload', todo)}
        ${button('remove', t('remove'), t('removeName', { name: s.name }), 'trash', files.some(isOurs) || entries.some((/** @type {any} */ e) => e.state === 'ours'))}
      </div>`;
    return { facts, more };
  }

  /** What belongs to one source. @param {any} r @param {(typeof SOURCES)[number]} s */
  source(r, s) {
    const on = isOn(r, s.id);
    const lib = s.library ? this.library(r, s) : null;
    const help = {
      razer: [t('razerHelp'), t('razerHelpOne')], logitech: t('logitechHelp'), lightfx: t('lightfxHelp'),
      corsair: t('corsairHelp'), steelseries: t('steelseriesHelp'), asus: t('asusHelp'),
    }[/** @type {'razer'} */ (s.id)];
    const needs = { corsair: t('corsairNeeds'), steelseries: t('steelseriesNeeds'), asus: t('asusNeeds') }[/** @type {'asus'} */ (s.id)];
    const c = r.sources?.[s.id];
    return html`<cd-card level="3" data-part="source" data-source=${s.id} .actions=${html`${stateBadge(r, s.id)}${sourceSwitch(r, s)}`}
        .heading=${s.name} .help=${help}>
      ${s.library || on ? html`<dl class="gl-facts">
        ${on && s.id === 'razer' ? endpoint(t('rest'), r.rest, `localhost:${r.rest?.port}`) : nothing}
        ${on && s.library ? endpoint(t('receiver'), r.library, `127.0.0.1:${r.library?.port}`) : nothing}
        ${on && !s.library ? html`${endpoint(t('connection'), c)}${c.listening ? fact(t('games'), String(c.clients ?? 0)) : nothing}` : nothing}
        ${lib?.facts}
      </dl>` : nothing}
      ${lib?.more}
      ${needs ? html`<p class="gl-sub">${needs}</p>` : nothing}
    </cd-card>`;
  }

  /** The way to administrator rights, when the libraries need them. @param {any} r */
  admin(r) {
    if (store.status?.admin === true || !onThisPc() || !SOURCES.some((s) => filesOf(r, s.id).some((f) => f.path))) return nothing;
    const run = (/** @type {any} */ e) => e.currentTarget.run(async () => {
      try {
        await askForAdmin();
        toast(t('restarts'), { kind: 'ok', timeout: 6000 });
      } catch (err) { reportError(err, t('adminFailed')); }
    });
    // An account that isn't an administrator gets no button: it can't work there.
    return html`<div class="gl-admin" data-part="admin"><span>${t('adminText')}</span><cd-help label=${t('adminAbout')} .text=${t('adminHelp')}></cd-help>
      ${canElevate() ? html`<cd-button small label=${t('runAdmin')} busy-label=${t('waiting')} @click=${run}></cd-button>` : html`<span>${notAdminText()}</span>`}</div>`;
  }

  render() {
    const r = status.value;
    if (!r || failed.value) return waiting();
    return html`${onThisPc() ? nothing : html`<cd-note text=${t('notHere')}></cd-note>`}
      ${this.apps(r)}
      ${this.admin(r)}
      ${repeat(sourcesInOrder(r), (s) => s.id, (s) => this.source(r, s))}`;
  }
}
customElements.define('cd-game-lighting-details', CdGameLightingDetails);

/** Shows the test pattern, as a game would. @param {any} button  the <cd-button> */
const showTest = (button) => button.run(async () => {
  try {
    const r = await api.post('/api/chroma/test', {});
    toast(t('testShown', { n: r?.seconds || 8 }), { kind: 'ok', timeout: 3000 });
    load();
  } catch (e) { reportError(e, t('testFailed')); }
});

/** The apps, each source's own things, and the test, in a dialog. */
function openDetails() {
  const dlg = openDialog({
    heading: t('title'),
    size: 'm',
    tall: true,
    body: html`<cd-game-lighting-details></cd-game-lighting-details>`,
    footer: html`<span class="left gl-test"><cd-button icon="play" label=${t('showTest')} ?disabled=${!onThisPc()}
        @click=${(/** @type {any} */ e) => showTest(e.currentTarget)}></cd-button>
        <cd-help label=${t('testAbout')} .text=${[t('testHelp'), t('testDevices')]}></cd-help></span>
      <cd-button autofocus label=${t('close')} @click=${() => dlg.close()}></cd-button>`,
  });
}

/* ─── The button ─── */

/** The page's "Game lighting" button with its menu; its dot shows while a source is on. */
class CdGameLighting extends CdElement {
  connectedCallback() {
    super.connectedCallback();
    load();
  }

  render() {
    const r = status.value;
    const on = r ? sourcesInOrder(r).filter((s) => isOn(r, s.id)).map((s) => s.name) : [];
    const title = !r ? t('heading') : on.length ? t('buttonOn', { names: formatList(on) }) : t('buttonOff');
    return html`<cd-popover placement="bottom-end" label=${t('title')} .content=${html`<cd-game-lighting-menu @details=${() => {
      /** @type {import('../kit/popover.js').CdPopover | null} */ (this.querySelector('cd-popover'))?.hide();
      openDetails();
    }}></cd-game-lighting-menu>`}><button type="button" class="btn" title=${title}>${icon('lighting')}<span>${t('title')}</span><span
      class=${on.length ? 'gl-dot on' : 'gl-dot'} aria-hidden="true"></span></button></cd-popover>`;
  }
}
customElements.define('cd-game-lighting', CdGameLighting);

/** The Games page's "Game lighting" button. */
export const lightingButton = () => document.createElement('cd-game-lighting');
