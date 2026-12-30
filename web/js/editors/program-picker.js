// Choosing games and programs: a dialog with the game in front, the games
// running, the games installed (Steam, Epic) and the games Candela knows, each
// with its icon, a search over them, and any program typed by its file name
// (`GET /api/programs`). The choice is a list of program file names
// (`cs2.exe`), as the settings keep them.

import { api, apiMaybe, h, icon, LONG_TIMEOUT } from '../core.js';
import { html, nothing, repeat } from '../base/lit.js';
import { hasProgram } from '../lib/osd.js';
import { initials, tileColors } from '../lib/game-library.js';
import { isObj } from '../lib/util.js';
import { openDialog } from '../kit/dialog.js';
import { pickRow } from '../kit/list.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/help.js';
import '../kit/input.js';
import { messages } from '../lib/i18n.js';

const tr = messages('shell.program-picker', {
  yourProfiles: 'Your profiles',
  also: 'also {list}',
  looking: 'Looking…',
  chooseGames: 'Choose games',
  inFront: 'In front',
  running: 'Running',
  chosen: 'Chosen',
  runningNow: 'Running now',
  installedGames: 'Installed games',
  installedPrograms: 'Installed programs',
  gamesCandelaKnows: 'Games Candela knows',
  otherProgramsRunning: 'Other programs running',
  add: 'Add {name}',
  showAll: 'Show all {n}',
  loading: 'Loading…',
  noMatch: 'Nothing matches. Type the program’s file name, such as game.exe, to add it.',
  searchLabel: 'Search games and programs',
  searchHint: 'Search, or type a program such as game.exe',
  lookAgain: 'Look again',
  aboutThisList: 'About this list',
  onlyThatPc: 'Only the PC Candela runs on can list its games and programs: type the program’s file name, such as game.exe.',
  gamesAndPrograms: 'Games and programs',
  chosenN: '{n} chosen',
  cancel: 'Cancel',
  done: 'Done',
  noneYet: 'None yet.',
  removeName: 'Remove {name}',
});

/** Most rows of "Other programs running" before "Show all". */
const OTHERS_SHOWN = 12;
const STORE = { steam: 'Steam', epic: 'Epic', candela: 'Candela', get profiles() { return tr('yourProfiles'); } };

/** `GET /api/programs`, kept for a while so the dialog opens at once the next time. */
let cache = null;
let cacheAt = 0;
const CACHE_MS = 30_000;
/** How soon a list whose installed games are still looked for is read again. */
export const LOOKING_MS = 1000;

/**
 * The games and programs to choose from; `null` where the service can't say
 * (another computer, an older service). `looking`: the installed games are being
 * looked for, so it is not kept.
 * @param {boolean} [fresh]  Looks for installed games again in all their folders, which may take long.
 */
export async function loadPrograms(fresh = false) {
  if (!fresh && cache && Date.now() - cacheAt < CACHE_MS) return cache;
  try {
    const d = fresh ? await api.get('/api/programs?refresh=1', { timeout: LONG_TIMEOUT }) : await apiMaybe('/api/programs');
    if (!isObj(d)) return null;
    cache = {
      front: isObj(d.front) && d.front.process ? d.front : null,
      running: Array.isArray(d.running) ? d.running.map(String) : [],
      games: Array.isArray(d.games) ? d.games.filter((g) => isObj(g) && g.process) : [],
      looking: d.looking === true,
    };
    cacheAt = cache.looking ? 0 : Date.now();
    return cache;
  } catch { return null; }
}

/** The games of the last answer, for names of programs. */
export const knownGames = () => cache?.games || [];

/**
 * A game's tile: its icon, else its initials on a colour of its own.
 * @param {{ name?: string, process: string, icon?: string | null }} g
 */
export function programIcon(g) {
  const name = g.name || g.process;
  const { top, bottom } = tileColors(name);
  const tile = h('span', { class: 'pp-icon', style: `background: linear-gradient(${top}, ${bottom})`, 'aria-hidden': 'true' }, initials(name.replace(/\.exe$/i, '')));
  if (g.icon) {
    const img = h('img', { src: g.icon, alt: '', loading: 'lazy', decoding: 'async' });
    img.addEventListener('error', () => img.remove(), { once: true });
    tile.append(img);
  }
  return tile;
}

/**
 * Opens the dialog; resolves with the new list, or `null` when cancelled.
 * @param {{ title?: string, intro?: string, chosen?: string[], max?: number }} opts
 * @returns {Promise<string[] | null>}
 */
export function pickPrograms({ title = tr('chooseGames'), intro = '', chosen = [], max = 64 } = {}) {
  return new Promise((resolve) => {
    let picked = [...chosen];
    /** `GET /api/programs`; undefined until it answered, null when it can't say. @type {any} */
    let data;
    let query = '';
    let closed = false;
    let allOthers = false;
    /** @type {string[] | null} */
    let answer = null;
    /** Each program's tile, made once: its picture doesn't load again at every change. @type {Map<string, HTMLElement>} */
    const tiles = new Map();
    const tile = (/** @type {any} */ g) => {
      const key = `${g.process}|${g.icon || ''}`;
      if (!tiles.has(key)) tiles.set(key, programIcon(g));
      return tiles.get(key);
    };

    const toggle = (/** @type {string} */ process, /** @type {boolean} */ on) => {
      if (on && !hasProgram(picked, process)) {
        if (picked.length < max) picked = [...picked, process];
      } else if (!on) picked = picked.filter((p) => !hasProgram([p], process));
      dlg.requestUpdate();
    };

    /** One row: a checkbox with the game's tile, name, program and where it comes from. @param {any} g */
    function row(g) {
      const on = hasProgram(picked, g.process);
      const others = Array.isArray(g.others) && g.others.length ? tr('also', { list: g.others.slice(0, 3).join(', ') }) : '';
      return pickRow({
        checked: on, disabled: !on && picked.length >= max, graphic: tile(g), heading: g.name || g.process,
        description: [g.name && g.name !== g.process ? g.process : '', others].filter(Boolean).join(' · ') || null,
        end: html`${g.front ? html`<cd-badge tone="ok">${tr('inFront')}</cd-badge>` : g.running ? html`<cd-badge tone="ok">${tr('running')}</cd-badge>` : nothing}${(g.sources || [])
          .filter((/** @type {string} */ s) => STORE[s]).map((/** @type {string} */ s) => html`<cd-badge>${STORE[s]}</cd-badge>`)}`,
        onChange: (v) => toggle(g.process, v),
      });
    }

    /** The lists, by heading, with what the search leaves of them. @returns {{ name: string, rows: any[], all?: number }[]} */
    function sections() {
      const q = query.trim().toLowerCase();
      const hit = (/** @type {any} */ g) => !q || `${g.name || ''} ${g.process} ${(g.others || []).join(' ')}`.toLowerCase().includes(q);
      const games = (data?.games || []).map((/** @type {any} */ g) => ({ ...g, front: !!data?.front && hasProgram([g.process], data.front.process) }));
      const inGames = (/** @type {string} */ p) => games.some((/** @type {any} */ g) => hasProgram([g.process], p));
      // Chosen programs no list has (typed, or a game since uninstalled).
      const own = picked.filter((p) => !inGames(p) && !(data?.running || []).some((/** @type {string} */ r) => hasProgram([r], p))).map((p) => ({ process: p, name: p }));
      const front = data?.front && !inGames(data.front.process) ? [{ process: data.front.process, name: data.front.process, front: true, running: true }] : [];
      const store = (/** @type {any} */ g) => (g.sources || []).some((/** @type {string} */ s) => s === 'steam' || s === 'epic');
      const still = games.filter((/** @type {any} */ g) => !g.running && !g.front);
      const others = (data?.running || []).filter((/** @type {string} */ p) => !inGames(p) && !(data?.front && hasProgram([data.front.process], p)) && !hasProgram(own.map((o) => o.process), p))
        .map((/** @type {string} */ p) => ({ process: p, name: p, running: true })).filter(hit);
      return [
        { name: tr('chosen'), rows: own.filter(hit) },
        { name: tr('runningNow'), rows: [...front, ...games.filter((/** @type {any} */ g) => g.running || g.front)].filter(hit) },
        { name: tr('installedGames'), rows: still.filter((/** @type {any} */ g) => store(g) && g.kind !== 'app').filter(hit) },
        { name: tr('installedPrograms'), rows: still.filter((/** @type {any} */ g) => store(g) && g.kind === 'app').filter(hit) },
        { name: tr('gamesCandelaKnows'), rows: still.filter((/** @type {any} */ g) => !store(g)).filter(hit) },
        { name: tr('otherProgramsRunning'), rows: allOthers || q ? others : others.slice(0, OTHERS_SHOWN), all: others.length },
      ].filter((s) => s.rows.length);
    }

    /** The typed program's file name, when no row has it. @param {{ rows: any[] }[]} shown */
    function typedProgram(shown) {
      const typed = query.trim().replace(/^.*[\\/]/, '');
      if (!typed || !/\.(exe|bin|x86_64)$|^[\w.-]+$/i.test(typed) || shown.some((s) => s.rows.some((g) => hasProgram([g.process], typed)))) return '';
      const name = /\.\w+$/.test(typed) ? typed : `${typed}.exe`;
      return hasProgram(picked, name) ? '' : name;
    }
    const add = (/** @type {string} */ name) => {
      toggle(name, true);
      query = '';
      /** @type {HTMLElement | null} */ (dlg.querySelector('cd-input'))?.focus();
    };

    const list = () => {
      const shown = sections();
      const typed = typedProgram(shown);
      return html`${typed ? html`<div><cd-button data-role="add-typed" icon="plus" label=${tr('add', { name: typed })} @click=${() => add(typed)}></cd-button></div>` : nothing}
        ${repeat(shown, (s) => s.name, (s) => html`<section class="dlg-part"><h3 class="pp-head">${s.name} <span class="muted">${s.rows.length}</span></h3>
          <ul class="kit-picks">${repeat(s.rows, (g) => g.process, row)}</ul>
          ${s.all && s.rows.length < s.all ? html`<div><cd-button small ghost label=${tr('showAll', { n: s.all })} @click=${() => { allOthers = true; dlg.requestUpdate(); }}></cd-button></div>` : nothing}</section>`)}
        ${shown.length || typed ? nothing : html`<p class="help">${data === undefined ? tr('loading') : tr('noMatch')}</p>`}`;
    };
    let again = 0;
    const load = async (fresh = false) => {
      clearTimeout(again);
      // A look that fails leaves the list as it is.
      data = await loadPrograms(fresh) ?? (data || null);
      dlg.requestUpdate();
      if (data?.looking && !closed) again = setTimeout(load, LOOKING_MS);
    };

    const dlg = openDialog({
      heading: title,
      size: 'm',
      tall: true,
      cls: 'pp-dialog',
      // Enter adds the program typed, if no row has it.
      submit: () => { const typed = typedProgram(sections()); if (typed) add(typed); },
      body: () => html`<div class="pp-bar"><cd-input autofocus type="search" label=${tr('searchLabel')} hide-label maxlength="64"
          placeholder=${tr('searchHint')} .value=${query} @input=${(/** @type {any} */ e) => { query = e.target.value ?? ''; dlg.requestUpdate(); }}></cd-input>
          <cd-button icon="refresh" label=${tr('lookAgain')} busy-label=${tr('looking')} @click=${(/** @type {any} */ e) => e.currentTarget.run(() => load(true))}></cd-button>
          ${intro ? html`<cd-help label=${tr('aboutThisList')} text=${intro}></cd-help>` : nothing}</div>
        ${data === null ? html`<cd-note text=${tr('onlyThatPc')}></cd-note>` : nothing}
        <div class="pp-list" role="group" aria-label=${tr('gamesAndPrograms')}>${list()}</div>`,
      footer: () => html`<span class="left muted" aria-live="polite">${tr('chosenN', { n: picked.length })}</span>
        <cd-button label=${tr('cancel')} @click=${() => dlg.close()}></cd-button>
        <cd-button primary label=${tr('done')} @click=${() => { answer = picked; dlg.close(); }}></cd-button>`,
      onClose: () => { closed = true; clearTimeout(again); resolve(answer); },
    });
    load();
  });
}

/**
 * Chips of chosen programs, by name with their tiles; `onRemove` takes one away.
 * @param {string[]} programs
 * @param {(process: string) => void} onRemove
 * @param {string} [empty]
 */
export function programChips(programs, onRemove, empty = tr('noneYet')) {
  const list = Array.isArray(programs) ? programs : [];
  if (!list.length) return h('span', { class: 'help' }, empty);
  const games = knownGames();
  return h('div', { class: 'chips pp-chips' }, ...list.map((p) => {
    const g = games.find((x) => hasProgram([x.process], p)) || { process: p, name: p };
    const name = g.name || p;
    return h('span', { class: 'chip pp-chip', title: p }, programIcon(g), h('span', {}, name),
      h('button', { type: 'button', class: 'icon-btn sm', 'aria-label': tr('removeName', { name }), onclick: () => onRemove(p) }, icon('x')));
  }));
}
