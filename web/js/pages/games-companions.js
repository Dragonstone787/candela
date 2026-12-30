// @ts-check
// Games page: programs that start with a game (TrackIR with War Thunder and Star
// Citizen), `games.companions` of the settings. `<cd-game-companions>` is a game's
// part of its side sheet: its programs, each with its state, "Close with the game",
// Edit and Remove, and Add. openCompanions() (the page's ⋯ menu) lists all the
// rules, also of programs that are no game here. Everything saves at once, with
// Undo; the editor saves on Save. lib/companions.js changes the rules.

import { CdElement } from '../base/element.js';
import { html, live, nothing, repeat, signal } from '../base/lit.js';
import { api, apiMaybe, reportError, store } from '../core.js';
import { poll } from '../ui.js';
import { onThisPc } from '../shell.js';
import { fmtClock } from '../lib/format.js';
import { formatList, messages } from '../lib/i18n.js';
import { uid } from '../lib/util.js';
import { cleanPath, gameNames, isProgramPath, MAX_WHEN, rulesOf, sameRule, startsWith, stateOf, titleOf, withGame, withoutGame, withPicked } from '../lib/companions.js';
import { knownGames, loadPrograms, pickPrograms, programChips } from '../editors/program-picker.js';
import { pickStartProgram } from '../editors/start-menu-picker.js';
import { openDialog } from '../kit/dialog.js';
import { toast } from '../kit/toast.js';
import '../kit/button.js';
import '../kit/form-row.js';
import '../kit/help.js';
import '../kit/input.js';
import '../kit/layout.js';
import '../kit/list.js';
import '../kit/switch.js';

/** @typedef {import('../lib/companions.js').Companion} Companion */

/** The words it shows, in one place for translations. */
const t = messages('games.companions', {
  part: 'Programs',
  title: 'Programs that start with games',
  menu: 'Programs that start with games…',
  menuDetail: 'Such as TrackIR with War Thunder',
  help: 'Starts a program when the game starts, unless it is open already. It gets no administrator rights from Candela; if it needs them, Windows asks you.',
  closeHelp: 'Candela asks the program to close, as its × does, some seconds after the game has ended, and only if Candela started it. A program that hides in the notification area may stay open.',
  add: 'Add…',
  addFor: 'Add a program that starts with {name}',
  none: 'None yet',
  close: 'Close with the game',
  closeOf: 'Close {name} with the game',
  edit: 'Edit {name}',
  remove: 'Remove {name}',
  use: 'Start {name} with its games',
  about: 'About programs that start with games',
  // What became of it.
  waiting: 'Waiting for the game',
  starting: 'Starting…',
  started: 'Started at {time}',
  already_running: 'Was open already',
  failed: 'Couldn’t start: {why}',
  closing: 'Closing…',
  closed: 'Closed at {time}',
  still_open: 'Still open',
  off: 'Off',
  // Changes.
  added: '{name} starts with {game}',
  removed: '{name} is removed',
  removedFrom: '{name} no longer starts with {game}',
  undone: 'Put back as it was',
  saveFailed: 'Couldn’t save it',
  // The editor.
  newTitle: 'New program',
  program: 'Program',
  programError: 'Needs the full path of an .exe or a shortcut',
  sameError: 'Another entry starts this already: add the game there',
  choose: 'Choose…',
  chooseProgram: 'Choose a program from the Start menu',
  args: 'Arguments',
  optional: 'Optional',
  when: 'Starts with',
  whenEmpty: 'No game yet',
  chooseGames: 'Choose the games it starts with',
  thisProgram: 'this program',
  cancel: 'Cancel',
  save: 'Save',
  done: 'Close',
});

/** The rules, null until read or where the service doesn't say (another computer, an older one). */
const rules = signal(/** @type {Companion[] | null} */ (null));
/** `GET /api/games/companions`' rules. */
const states = signal(/** @type {any[]} */ ([]));

/** Whether this PC's Candela can start programs with games. */
export const companionsHere = () => onThisPc() && store.status?.platform === 'windows' && rules.value !== null;

/** The rules as last read. */
export const companionRules = () => rules.value || [];

/** Takes the rules from `GET /api/settings`' answer. @param {any} settings */
export function readCompanions(settings) {
  rules.value = Array.isArray(settings?.games?.companions) ? rulesOf(settings) : null;
}

async function loadStates() {
  if (!rules.value?.length) return;
  const r = await apiMaybe('/api/games/companions').catch(() => null);
  if (Array.isArray(r?.rules)) states.value = r.rules;
}

/** Saves `list` as all the rules. @param {Companion[]} list */
async function put(list) {
  await api.patch('/api/settings', { games: { companions: list } });
  rules.value = list;
  loadStates();
}

/**
 * Changes the rules as the service has them now, and saves them; with `said`, a
 * toast with Undo. Resolves to whether it was saved.
 * @param {(now: Companion[]) => Companion[]} how @param {string} [said]
 */
async function change(how, said = '') {
  let before;
  try {
    before = rulesOf(await api.get('/api/settings'));
    await put(how(before));
  } catch (e) {
    reportError(e, t('saveFailed'));
    apiMaybe('/api/settings').then(readCompanions).catch(() => {});
    return false;
  }
  const kept = before;
  if (said) {
    toast(said, {
      kind: 'ok',
      undo: async () => {
        try { await put(kept); toast(t('undone'), { kind: 'ok', timeout: 1800 }); } catch (e) { reportError(e, t('saveFailed')); }
      },
    });
  }
  return true;
}

/** Changes one rule. @param {Companion} rule @param {Partial<Companion>} to */
const changeOne = (rule, to) => change((now) => now.map((r) => (sameRule(r, rule) ? { ...r, ...to } : r)));

/** What became of a rule's program, in words and its tone. @param {Companion} rule @returns {[string, string]} */
function stateText(rule) {
  const s = rule.enabled ? stateOf(states.value, rule) : { state: 'off' };
  const time = typeof s?.at === 'number' ? fmtClock(new Date(s.at * 1000)) : '';
  switch (s?.state) {
    case 'off': return [t('off'), ''];
    case 'starting': return [t('starting'), ''];
    case 'started': return [t('started', { time }), 'ok'];
    case 'already_running': return [t('already_running'), ''];
    case 'failed': return [t('failed', { why: String(s.error || '') }), 'bad'];
    case 'closing': return [t('closing'), ''];
    case 'closed': return [t('closed', { time }), ''];
    case 'still_open': return [t('still_open'), 'warn'];
    default: return [t('waiting'), ''];
  }
}

/** @param {Companion} rule */
const stateLine = (rule) => {
  const [text, tone] = stateText(rule);
  return html`<span class=${`gls-sub gls-state ${tone}`} data-part="state">${text}</span>`;
};

/** Edit and Remove. @param {Companion} rule @param {() => void} remove */
const tools = (rule, remove) => {
  const name = titleOf(rule);
  return html`<span class="gc-tools">
    <cd-button small icon-only icon="edit" label=${t('edit', { name })} @click=${() => editCompanion(rule)}></cd-button>
    <cd-button small icon-only icon="x" label=${t('remove', { name })} @click=${remove}></cd-button>
  </span>`;
};

/* ─── A game's part of its side sheet ─── */

class CdGameCompanions extends CdElement {
  static properties = { game: { attribute: false }, games: { attribute: false } };

  constructor() {
    super();
    /** The game (lib/game-library.js, LibraryGame). @type {any} */
    this.game = null;
    /** All the games of the library. @type {any[]} */
    this.games = [];
  }

  connectedCallback() {
    super.connectedCallback();
    poll(loadStates, 3000, this.life);
  }

  async add() {
    const g = this.game;
    const picked = await pickStartProgram();
    if (picked) await change((now) => withGame(now, picked, g, this.games), t('added', { name: titleOf(picked), game: g.name }));
  }

  /** @param {Companion} rule */
  drop(rule) {
    const g = this.game;
    change((now) => withoutGame(now, rule, g, this.games), t('removedFrom', { name: titleOf(rule), game: g.name }));
  }

  render() {
    const g = this.game;
    if (!g || !companionsHere()) return nothing;
    const mine = companionRules().filter((r) => startsWith(r, g, this.games));
    return html`<section class="gls-part" data-part="companions">
      <div class="gls-head"><h3>${t('part')}</h3><cd-help label=${t('part')} .text=${[t('help'), t('closeHelp')]}></cd-help>
        <cd-button class="gls-go" small ghost icon="plus" label=${t('add')} full-label=${t('addFor', { name: g.name })} @click=${() => this.add()}></cd-button>
      </div>
      ${mine.length ? html`<ul class="gc-rows">${repeat(mine, (r) => `${r.program}\n${r.args}`, (r) => html`<li class="gc-row">
          <span class="gc-text"><span class="gc-name" title=${`${r.program} ${r.args}`.trim()}>${titleOf(r)}</span>${stateLine(r)}</span>
          ${tools(r, () => this.drop(r))}
          <cd-switch hide-label label=${t('closeOf', { name: titleOf(r) })} text=${t('close')} ?checked=${live(r.close)}
            @change=${(/** @type {any} */ e) => changeOne(r, { close: e.currentTarget.checked })}></cd-switch>
        </li>`)}</ul>` : html`<span class="gls-faint">${t('none')}</span>`}
    </section>`;
  }
}
customElements.define('cd-game-companions', CdGameCompanions);

/* ─── All the rules, from the ⋯ menu ─── */

class CdCompanionList extends CdElement {
  static properties = { _games: { state: true } };

  constructor() {
    super();
    /** The games' names. @type {any[]} */
    this._games = knownGames();
  }

  connectedCallback() {
    super.connectedCallback();
    poll(loadStates, 3000, this.life);
    loadPrograms().then((p) => { this._games = p?.games || []; });
  }

  /** @param {Companion} r */
  row(r) {
    const name = titleOf(r);
    const [status, tone] = stateText(r);
    return html`<cd-item class="gc-item" heading=${name} full-heading=${`${r.program} ${r.args}`.trim()} description=${formatList(gameNames(r, this._games))}
      status=${status} tone=${tone === 'bad' || tone === 'warn' ? tone : ''} ?dim=${!r.enabled}
      .start=${html`<cd-switch hide-label label=${t('use', { name })} ?checked=${live(r.enabled)}
        @change=${(/** @type {any} */ e) => changeOne(r, { enabled: e.currentTarget.checked })}></cd-switch>`}
      .after=${tools(r, () => change((now) => now.filter((x) => !sameRule(x, r)), t('removed', { name })))}></cd-item>`;
  }

  render() {
    const list = companionRules();
    return html`<div class="gc-bar"><cd-help label=${t('about')} .text=${[t('help'), t('closeHelp')]}></cd-help>
        <cd-button small icon="plus" label=${t('add')} full-label=${t('newTitle')} @click=${() => editCompanion(null)}></cd-button></div>
      ${list.length ? html`<cd-list label=${t('title')}>${repeat(list, (r) => `${r.program}\n${r.args}`, (r) => this.row(r))}</cd-list>`
        : html`<p class="gl-wait">${t('none')}</p>`}`;
  }
}
customElements.define('cd-companion-list', CdCompanionList);

/** Opens the list of all the rules. */
export function openCompanions() {
  apiMaybe('/api/settings').then(readCompanions).catch(() => {});
  const d = openDialog({
    heading: t('title'),
    size: 'm',
    body: html`<cd-companion-list></cd-companion-list>`,
    footer: html`<cd-button autofocus label=${t('done')} @click=${() => d.close()}></cd-button>`,
  });
}

/** The ⋯ menu's entry. */
export const companionsEntry = () => (companionsHere()
  ? [{ label: t('menu'), detail: t('menuDetail'), icon: 'play', onSelect: () => openCompanions() }] : []);

/* ─── The editor ─── */

/** Opens the editor of `rule` (null: a new one). @param {Companion | null} rule */
function editCompanion(rule) {
  /** @type {Companion} */
  const draft = rule ? { ...rule, games: [...rule.games], when: [...rule.when] } : { enabled: true, name: '', games: [], when: [], program: '', args: '', close: false };
  const first = JSON.stringify(draft);
  const programId = uid('gc-program');
  let tried = false;
  let busy = false;

  /** @param {Partial<Companion>} to */
  const set = (to) => { Object.assign(draft, to); d.requestUpdate(); };
  const starters = () => [...draft.games, ...draft.when];
  const taken = () => companionRules().some((r) => sameRule(r, draft) && !(rule && sameRule(r, rule)));
  const pathError = () => (!isProgramPath(draft.program) ? t('programError') : taken() ? t('sameError') : '');
  const save = async () => {
    tried = true;
    d.requestUpdate();
    if (pathError() || !starters().length || busy) return;
    busy = true;
    // A rule removed meanwhile is added again.
    const ok = await change((now) => (rule && now.some((r) => sameRule(r, rule)) ? now.map((r) => (sameRule(r, rule) ? { ...draft } : r)) : [...now, { ...draft }]));
    busy = false;
    if (ok) d.close(); else d.requestUpdate();
  };

  const d = openDialog({
    heading: rule ? titleOf(rule) : t('newTitle'),
    size: 'm',
    submit: save,
    unsaved: () => (JSON.stringify(draft) !== first && !busy ? (draft.program ? titleOf(draft) : t('thisProgram')) : null),
    body: () => html`<cd-form class="gc-form">
      <cd-form-row label=${t('program')} control-id=${programId} .content=${html`<div class="gc-path">
        <cd-input autofocus hide-label label=${t('program')} control-id=${programId} private="parts" .value=${draft.program} maxlength="512" error=${tried ? pathError() : ''}
          @change=${(/** @type {any} */ e) => { const program = cleanPath(e.currentTarget.value); if (program !== draft.program) set({ program, name: '' }); }}></cd-input>
        <cd-button label=${t('choose')} full-label=${t('chooseProgram')}
          @click=${async () => { const p = await pickStartProgram(); if (p) set({ program: p.program, name: p.name }); }}></cd-button></div>`}></cd-form-row>
      <cd-input layout="row" label=${t('args')} .value=${draft.args} maxlength="1024" placeholder=${t('optional')}
        @change=${(/** @type {any} */ e) => set({ args: String(e.currentTarget.value || '').trim() })}></cd-input>
      <cd-form-row group label=${t('when')} error=${tried && !starters().length ? t('whenEmpty') : ''} .content=${html`<div class="gc-when">
        ${starters().length ? programChips(starters(), (p) => set({ games: draft.games.filter((x) => x !== p), when: draft.when.filter((x) => x !== p) })) : nothing}
        <cd-button label=${t('choose')} full-label=${t('chooseGames')}
          @click=${async () => { const picked = await pickPrograms({ title: t('chooseGames'), chosen: starters(), max: MAX_WHEN }); if (picked) set(withPicked(draft, picked, knownGames())); }}></cd-button></div>`}></cd-form-row>
      <cd-switch layout="row" label=${t('close')} help=${t('closeHelp')} ?checked=${live(draft.close)}
        @change=${(/** @type {any} */ e) => set({ close: e.currentTarget.checked })}></cd-switch>
    </cd-form>`,
    footer: html`<cd-button label=${t('cancel')} @click=${() => d.tryClose()}></cd-button>
      <cd-button label=${t('save')} primary type="submit"></cd-button>`,
  });
  // The games' names and pictures, for the chips.
  loadPrograms().then(() => d.requestUpdate());
}
