// Settings of one game, kept with the game (its card on the Games page and its
// data source) rather than in Settings: War Thunder's telemetry address, your
// in-game name, its log folder and extra HUD messages. They are saved under `games` in the configuration file
// (`games.war_thunder` where they always were, so older settings keep working).

import { clone, isObj } from '../lib/util.js';
import { api, apiMaybe, h, icon, reportError, toast } from '../core.js';
import { html, nothing } from '../base/lit.js';
import { openDialog } from '../kit/dialog.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/form-row.js';
import '../kit/input.js';
import '../kit/layout.js';
import '../kit/switch.js';
import { messages } from '../lib/i18n.js';

const tr = messages('games.settings', {
  saving: 'Saving…',
  telemetryAddress: 'Telemetry address',
  telemetryHelp: 'Where War Thunder serves its telemetry, normally http://127.0.0.1:8111.',
  yourInGameName: 'Your in-game name',
  nameHelp: 'Lets Candela tell your kills and deaths from other players’ in the game’s messages. If you hide your name in the game, enter the name its kill feed shows you as. Or let Candela read it from the game’s log files (below).',
  notSet: 'Not set',
  fromLogs: 'Read my name from the game’s log files',
  fromLogsHelp: 'Off unless you turn it on. When your name above is empty, Candela reads it from War Thunder’s own log files (.game_logs) after you log in. Only the name is taken; nothing is sent anywhere and nothing touches the game.',
  gameLogFolder: 'Game log folder',
  logFolderHelp: 'Only used when Candela reads your name from the log files and can’t find them: the .game_logs folder inside the War Thunder folder.',
  findAutomatically: 'Find automatically',
  couldntLoadTheSettings: 'Couldn’t load the settings',
  inConfigFile: 'This service version keeps these settings in its configuration file',
  saved: '{name} settings saved',
  heading: '{name} settings',
  theSettings: 'the {name} settings',
  use: 'Use {name}',
  useHelp: 'Reads the game’s local telemetry while it runs. Off: Candela doesn’t look for the game at all.',
  extraHudMessages: 'Extra HUD messages',
  hudHelp: 'For game languages or messages Candela doesn’t read yet: a regular expression matched against each HUD message fires an event. {player} stands for your name.',
  on: 'On',
  off: 'Off',
  notSaved: 'Not saved.',
  cancel: 'Cancel',
  save: 'Save',
  patternN: 'Message pattern {n}',
  eventN: 'Event {n}',
  removePattern: 'Remove pattern {n}',
  noPatterns: 'None: Candela reads the game’s messages in the languages it knows.',
  addPattern: 'Add pattern',
});

/** The games whose built-in integration has settings: adapter id → settings key under `games`. */
export const GAME_SETTINGS = { wt: 'war_thunder' };

/** Whether game (adapter) `id` has settings of its own. @param {string} id */
export const hasGameSettings = (id) => Object.hasOwn(GAME_SETTINGS, id);

/** The fields of War Thunder's settings: key, label, help, placeholder. */
const wtFields = () => [
  ['url', tr('telemetryAddress'), tr('telemetryHelp'), 'http://127.0.0.1:8111'],
  ['player_name', tr('yourInGameName'), tr('nameHelp'), tr('notSet')],
  ['find_name_in_logs', tr('fromLogs'), tr('fromLogsHelp')],
  ['game_logs', tr('gameLogFolder'), tr('logFolderHelp'), tr('findAutomatically')],
];
const NULLABLE = new Set(['player_name', 'game_logs']);

/**
 * Opens the settings of game `id` (see [`GAME_SETTINGS`]) in a dialog; `onSaved`
 * runs after they are saved.
 * @param {string} id
 * @param {{ name?: string, onSaved?: () => void }} [opts]
 */
export async function openGameSettings(id, { name = 'War Thunder', onSaved } = {}) {
  const key = GAME_SETTINGS[id];
  if (!key) return;
  let settings;
  try { settings = await api.get('/api/settings'); } catch (e) { reportError(e, tr('couldntLoadTheSettings')); return; }
  const saved = isObj(settings?.games?.[key]) ? settings.games[key] : null;
  if (!saved) { toast(tr('inConfigFile'), { kind: 'warn' }); return; }
  const draft = clone(saved);
  let error = '';
  const changed = () => JSON.stringify(draft) !== JSON.stringify(saved);
  const touch = (/** @type {string} */ k, /** @type {any} */ v) => { draft[k] = v; dlg.requestUpdate(); };

  /** A field of {@link wtFields}: a switch or text. */
  const field = (/** @type {string[]} */ [k, label, help, placeholder]) => {
    if (!(k in draft) && !['url', 'player_name'].includes(k)) return nothing;
    if (typeof draft[k] === 'boolean') return onOff(label, help, draft[k], (v) => touch(k, v));
    return html`<cd-input layout="row" label=${label} help=${help} placeholder=${placeholder || ''} .private=${k === 'player_name' ? true : 'parts'} .value=${draft[k] ?? ''}
      @input=${(/** @type {any} */ e) => { const v = (e.target.value ?? '').trim(); touch(k, NULLABLE.has(k) ? v || null : v); }}></cd-input>`;
  };

  async function save() {
    if (!changed()) return;
    await saveButton(dlg).run(async () => {
      try {
        // A merge patch: the rest of the game settings stay as they are.
        await api.patch('/api/settings', { games: { [key]: draft } });
        dlg.close();
        toast(tr('saved', { name }), { kind: 'ok' });
        onSaved?.();
      } catch (e) {
        error = e.message;
        dlg.requestUpdate();
      }
    });
  }

  const dlg = openDialog({
    heading: tr('heading', { name }),
    size: 'm',
    submit: save,
    unsaved: () => (changed() ? tr('theSettings', { name }) : null),
    body: () => html`<cd-stack gap="l"><cd-form>
        ${onOff(tr('use', { name }), tr('useHelp'), draft.enabled !== false, (v) => touch('enabled', v), { autofocus: true })}
        ${wtFields().map(field)}
        ${Array.isArray(draft.hud_patterns) ? html`<cd-form-row group label=${tr('extraHudMessages')}
          help=${tr('hudHelp')}
          .content=${hudPatterns(draft.hud_patterns, () => dlg.requestUpdate())}></cd-form-row>` : nothing}
      </cd-form>${notSaved(error)}</cd-stack>`,
    footer: () => foot(dlg, changed()),
  });
}

/** A switch as a form's row, with On or Off beside it. @param {string} label @param {string} help @param {boolean} on @param {(on: boolean) => void} set @param {{ disabled?: boolean, autofocus?: boolean }} [o] */
const onOff = (label, help, on, set, { disabled = false, autofocus = false } = {}) => html`<cd-switch layout="row" ?autofocus=${autofocus} label=${label} text=${on ? tr('on') : tr('off')} help=${help}
  .checked=${on} ?disabled=${disabled} @change=${(/** @type {any} */ e) => set(e.target.checked)}></cd-switch>`;

/** Why saving failed. @param {string} error */
const notSaved = (error) => html`<div role="alert">${error ? html`<cd-note tone="bad" heading=${tr('notSaved')} text=${error}></cd-note>` : nothing}</div>`;

/** @typedef {import('../kit/dialog.js').CdDialog} CdDialog */
/** @param {CdDialog} dlg @param {boolean} changed */
const foot = (dlg, changed) => html`<cd-button label=${tr('cancel')} @click=${() => dlg.tryClose()}></cd-button>
  <cd-button data-role="save" type="submit" primary label=${tr('save')} busy-label=${tr('saving')} ?disabled=${!changed}></cd-button>`;

/** @param {CdDialog} dlg @returns {import('../kit/button.js').CdButton} */
const saveButton = (dlg) => /** @type {any} */ (dlg.querySelector('[data-role="save"]'));

/**
 * An editor of War Thunder's extra HUD patterns: a regular expression and the
 * event it fires, per row.
 * @param {{ pattern: string, event: string }[]} list  changed in place
 * @param {() => void} changed
 */
function hudPatterns(list, changed) {
  const add = async (/** @type {any} */ e) => {
    const box = e.currentTarget.closest('.hud-rows');
    list.push({ pattern: '', event: 'kill' });
    changed();
    await new Promise((done) => { requestAnimationFrame(done); });
    /** @type {HTMLElement | null} */ (box?.querySelector('.hud-row:last-of-type cd-input'))?.focus();
  };
  return html`<div class="hud-rows">
    ${list.length ? list.map((p, i) => html`<div class="hud-row">
      <cd-input label=${tr('patternN', { n: i + 1 })} hide-label placeholder=${'^{player} \\(.+\\) destroyed '} .value=${p.pattern || ''}
        @input=${(/** @type {any} */ e) => { p.pattern = e.target.value ?? ''; changed(); }}></cd-input>
      <cd-input label=${tr('eventN', { n: i + 1 })} hide-label placeholder=${'kill'} .value=${p.event || ''}
        @input=${(/** @type {any} */ e) => { p.event = (e.target.value ?? '').trim(); changed(); }}></cd-input>
      <cd-button ghost icon-only icon="trash" label=${tr('removePattern', { n: i + 1 })} @click=${() => { list.splice(i, 1); changed(); }}></cd-button></div>`)
    : html`<p class="help">${tr('noPatterns')}</p>`}
    <div><cd-button small icon="plus" label=${tr('addPattern')} @click=${add}></cd-button></div>
  </div>`;
}

/* ─── Game icons ─── */

/**
 * A game's icon: the picture the service takes from the game installed on this PC
 * (`GET /api/games/icons/{id}`), else a neutral glyph. Candela never ships or
 * downloads game art.
 * @param {string | null | undefined} src  the catalogue's `icon`
 * @param {{ size?: 'sm' | 'md' | 'lg', glyph?: string }} [opts]
 */
export function gameIcon(src, { size = 'md', glyph = 'games' } = {}) {
  const box = h('span', { class: `game-ico ${size}`, 'aria-hidden': 'true' });
  const fallback = () => box.replaceChildren(icon(glyph));
  if (typeof src === 'string' && src.startsWith('/api/games/icons/')) {
    const img = h('img', { src, alt: '', decoding: 'async', loading: 'lazy', draggable: 'false' });
    img.addEventListener('error', fallback, { once: true });
    box.classList.add('has-img');
    box.append(img);
  } else fallback();
  return box;
}

/**
 * Every game Candela can follow (`GET /api/games/catalog`): built in, the user's
 * adapters and the templates, with whether each is installed and its icon. `[]`
 * from a service without it.
 * @returns {Promise<any[]>}
 */
export async function loadCatalog() { return (await readCatalog()).games; }

/** `loadCatalog`, and whether the service looks for some of the games again (`looking`): what it says of them may change. */
export async function readCatalog() {
  const c = await apiMaybe('/api/games/catalog');
  return { games: Array.isArray(c?.games) ? c.games.filter(isObj) : [], looking: c?.looking === true };
}
