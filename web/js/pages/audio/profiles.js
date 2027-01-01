// @ts-check
// The Audio page's Game profiles panel (`/api/audio/game-profiles`, docs/develop/api/audio-programs.md
// "Programs, ChatMix and game profiles"): "Switch with the game in front", and
// the table of programs, each row with a headphones preset, a microphone
// preset, a ChatMix value and an output (each "Leave as it is" by default),
// Remove, and "Everything else" last, for while none of them is in front. The
// row that applies now is marked, with the program in front. Add a program
// opens a window with the programs that have sound open or are remembered, and
// a field for any other program's file. Without the Audio effects module the
// presets are left as they are, and the panel says so.
//
// The page's header has its button once the service answers
// (`AudioExtras.profilesShown`); asked every two seconds while the page shows
// (the overview says which profile holds ChatMix and set the output). Changes
// from this PC only, each with Undo in its toast.

import { html, live, nothing, repeat } from '../../base/lit.js';
import { api } from '../../lib/api.js';
import { isObj } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import {
  activeRow, chatmixChoices, newRow, outputsOf, problemsOf, profileUndo, profilesOf, programKey, programProblem, rowName, sameProgram,
} from '../../lib/audio-apps.js';
import { presetLabel } from '../../lib/micfx.js';
import { poll } from '../../ui.js';
import { toast } from '../../kit/toast.js';
import '../../kit/button.js';
import '../../kit/dialog.js';
import '../../kit/input.js';
import '../../kit/select.js';
import '../../kit/switch.js';
import { card, settingRow } from '../settings/parts.js';
import { here, save } from '../settings/store.js';

/** @typedef {import('../../lib/audio-apps.js').ProfileRow} ProfileRow */
/** @typedef {NonNullable<ReturnType<typeof profilesOf>>} Profiles */
/** @typedef {import('../../base/lit.js').ReactiveController} ReactiveController */

/** The words of the panel, in one place for translations. */
const t = messages('audio.profiles', {
  heading: 'Switch with the game in front',
  nothingToUndo: 'Nothing to undo: that row was changed again since.',
  text: 'When a program in this table is in front, its row applies; with none of them in front, Everything else does (without it, everything goes back as you set it). A change counts after 2 s, so a quick look at another window changes nothing.',
  on: 'Switch audio profiles with the game in front',
  onText: 'Off, nothing here changes your sound.',
  turnedOn: 'Audio profiles switch with the game in front',
  turnedOff: 'Audio profiles no longer switch',
  running: 'Here Candela can’t tell which window is in front: the first row whose program runs applies.',
  noEffects: 'The headphones and microphone presets need the Audio effects module (Modules page); without it they are left as they are.',
  table: 'Audio profiles per program',
  program: 'Program',
  headphones: 'Headphones',
  microphone: 'Microphone',
  chatmix: 'ChatMix',
  output: 'Output',
  leave: 'Leave as it is',
  everythingElse: 'Everything else',
  everythingElseText: 'While none of them is in front',
  appliesNow: 'Applies now',
  appliesTo: 'Applies now: {name}.',
  inFront: 'In front now: {exe}',
  noneApplies: 'No row applies now: your sound is as you set it.',
  off: 'Off: no row applies.',
  remove: 'Remove',
  removeOf: 'Remove {name}’s row',
  removed: '{name}’s row is removed',
  // A cell of the table: a program's (or everything else's) headphones, microphone, ChatMix or output.
  cell: '{name}: {what}',
  changed: '{name}, {what}: {to}',
  addProgram: 'Add a program',
  addText: 'Its row starts with everything left as it is; choose what changes while it is in front.',
  programs: 'Programs with sound open, and those Candela remembers',
  noPrograms: 'No program has sound open now.',
  other: 'Another program',
  otherText: 'Its program file, as Task Manager’s Details tab names it.',
  file: 'Program file',
  add: 'Add',
  addOne: 'Add {name}',
  addOther: 'Add another program',
  added: '{name} has a row now',
  has: 'Has a row',
  problems: 'What went wrong lately',
  notConnected: 'An output not connected now',
  notConnectedNamed: '{name}, not connected',
});

/**
 * The Game profiles tab.
 * @implements {ReactiveController}
 */
export class AudioProfiles {
  /**
   * @param {import('../../base/element.js').CdElement & { route?: string[] }} host
   * @param {import('./programs.js').AudioPrograms} programs  The programs and outputs to choose from.
   */
  constructor(host, programs) {
    this.host = host;
    this.programs = programs;
    host.addController(this);
    /** `GET /api/audio/game-profiles`, or null until it answers (and with a service without them). @type {any} */
    this.gp = null;
    /** When to ask again (ms); Infinity with a service without them. */
    this.nextAt = 0;
    /** Whether the service answered once (or couldn't). */
    this.answered = false;
    this.changing = 0;
    this.sent = 0;
    /** The window to add a program is open, and what is typed in its field. */
    this.adding = false;
    this.typed = '';
    /** @type {{ now: () => void } | null} */
    this.refresh = null;
  }

  hostConnected() {
    this.nextAt = 0;
    this.refresh = poll(() => this.#ask(), 500, this.host.life);
  }

  /** Asks again now (the page opened). */
  now() {
    if (this.nextAt !== Infinity) this.nextAt = 0;
    this.refresh?.now();
  }

  async #ask() {
    // This PC's only: they name the program in front.
    if (Date.now() < this.nextAt || !here()) return;
    // Every two seconds while the page shows: the one that applies is named on the page.
    this.nextAt = Date.now() + 1900;
    const sent = this.sent;
    let v;
    try {
      v = await api.get('/api/audio/game-profiles');
    } catch (e) {
      this.nextAt = /** @type {any} */ (e).missing ? Infinity : Date.now() + 10000;
      if (!this.answered) { this.answered = true; this.host.requestUpdate(); }
      return;
    }
    this.answered = true;
    if (!this.host.isConnected || this.changing || sent !== this.sent) return;
    this.gp = profilesOf(v) ? v : null;
    this.host.requestUpdate();
  }

  /** The table as the tab shows it, or null. */
  view() {
    return profilesOf(this.gp);
  }

  /** The name of the row that applies now ('' none, or Everything else's). */
  profileName() {
    const gp = this.view();
    if (!gp || !gp.enabled) return '';
    const i = activeRow(gp);
    if (i === null) return '';
    if (i < 0) return t('everythingElse');
    return rowName(gp.rows[i], this.programs.list());
  }

  /** The output the row that applies now makes the default ('' none). */
  outputBy() {
    const gp = this.view();
    if (!gp || !gp.enabled) return '';
    const i = activeRow(gp);
    const row = i === null ? null : i < 0 ? gp.everythingElse : gp.rows[i];
    return row?.output ?? '';
  }

  /**
   * Sends a change of the table, shown at once, with Undo: `undo` works out
   * what to send back from the table as it is when Undo is pressed
   * (`profileUndo`), so it never puts back rows changed since.
   * @param {Record<string, unknown>} change  What `PATCH` gets.
   * @param {(() => Record<string, unknown> | null) | null} undo
   * @param {string} row @param {string} done
   */
  async set(change, undo, row, done) {
    if (isObj(this.gp)) this.gp = { ...this.gp, ...change };
    this.changing += 1;
    const mine = ++this.sent;
    this.host.requestUpdate();
    await save(row, async () => {
      const r = await api.patch('/api/audio/game-profiles', change);
      if (isObj(r) && mine === this.sent) this.gp = r;
    }, {
      done,
      undo: undo ? () => {
        const back = undo();
        if (back) this.set(back, null, row, '');
        else toast(t('nothingToUndo'), { timeout: 3000 });
      } : undefined,
    });
    this.changing -= 1;
    this.nextAt = 0;
    this.host.requestUpdate();
  }

  /**
   * Changes one field of a row (`i`; -1 is Everything else).
   * @param {Profiles} gp @param {number} i @param {keyof ProfileRow} key @param {unknown} value @param {string} said  What changed, in words.
   */
  #setCell(gp, i, key, value, said) {
    if (i < 0) {
      const before = gp.everythingElse;
      const next = { ...(before ?? newRow('')), program: '', [key]: value };
      // Everything else that wasn't there: Undo takes it out again.
      this.set({ everything_else: next }, () => (before ? profileUndo(this.gp, { cell: { program: '', key, before: before[key], after: value } })
        : { everything_else: null }), 'game-profiles-table', said);
      return;
    }
    const was = gp.rows[i];
    const rows = gp.rows.map((r, j) => (j === i ? { ...r, [key]: value } : r));
    this.set({ rows }, () => profileUndo(this.gp, { cell: { program: was.program, key, before: was[key], after: value } }), 'game-profiles-table', said);
  }

  /** @param {Profiles} gp @param {number} i */
  #remove(gp, i) {
    const name = rowName(gp.rows[i], this.programs.list());
    const row = gp.rows[i];
    this.set({ rows: gp.rows.filter((_, j) => j !== i) }, () => profileUndo(this.gp, { removed: { row, index: i } }), 'game-profiles-table', t('removed', { name }));
  }

  /** @param {Profiles} gp @param {string} program @param {string} name */
  async #add(gp, program, name) {
    const row = newRow(program.trim().toLowerCase(), name);
    this.adding = false;
    this.typed = '';
    await this.set({ rows: [...gp.rows, row] }, () => profileUndo(this.gp, { added: row.program }), 'game-profiles-table', t('added', { name: name || row.program }));
  }

  /**
   * A cell's list.
   * @param {Profiles} gp @param {number} i @param {string} name @param {keyof ProfileRow} key @param {string} what
   * @param {{ value: string, label: string }[]} options @param {string} value @param {boolean} off
   */
  #cell(gp, i, name, key, what, options, value, off) {
    return html`<td data-label=${what}><cd-select small label=${t('cell', { name, what })} hide-label .options=${options} value=${value} ?disabled=${off}
      data-role=${`gp-${key}-${i < 0 ? 'else' : i}`}
      @change=${(/** @type {Event} */ e) => {
        const v = String(/** @type {any} */ (e.currentTarget).value);
        const to = options.find((o) => o.value === v)?.label ?? v;
        this.#setCell(gp, i, key, v === '' ? null : key === 'chatmix' ? Number(v) : v, t('changed', { name, what, to }));
      }}></cd-select></td>`;
  }

  /**
   * A row of the table: its program, its four choices, Remove.
   * @param {Profiles} gp @param {ProfileRow | null} row @param {number} i  -1 for Everything else.
   * @param {{ value: string, label: string }[]} outputs @param {boolean} active @param {boolean} off
   */
  #row(gp, row, i, outputs, active, off) {
    const r = row ?? newRow('');
    const name = i < 0 ? t('everythingElse') : rowName(r, this.programs.list());
    const leave = { value: '', label: t('leave') };
    const presets = (/** @type {{ id: string, name: string }[]} */ list) => [leave, ...list.map((p) => ({ value: p.id, label: presetLabel(p.id, p.name) }))];
    const outs = [leave, ...outputs];
    if (r.output && !outs.some((o) => o.value === r.output)) {
      outs.push({ value: r.output, label: r.output_name ? t('notConnectedNamed', { name: r.output_name }) : t('notConnected') });
    }
    const pOff = off || !gp.effects;
    return html`<tr class=${active ? 'gp-active' : nothing} data-row=${i < 0 ? '*' : programKey(r.program)}>
      <th scope="row"><span class="gp-program"><b>${name}</b>
        <small class="settings-muted">${i < 0 ? t('everythingElseText') : r.program}</small>
        ${active ? html`<span class="audio-chip ok" data-role="gp-active">${t('appliesNow')}</span>` : nothing}</span></th>
      ${this.#cell(gp, i, name, 'headphones', t('headphones'), presets(gp.headphones), r.headphones ?? '', pOff)}
      ${this.#cell(gp, i, name, 'microphone', t('microphone'), presets(gp.microphone), r.microphone ?? '', pOff)}
      ${this.#cell(gp, i, name, 'chatmix', t('chatmix'), chatmixChoices(r.chatmix), r.chatmix === null ? '' : String(r.chatmix), off)}
      ${this.#cell(gp, i, name, 'output', t('output'), outs, r.output ?? '', off)}
      <td class="gp-remove">${i < 0 ? nothing : html`<cd-button small ghost icon="trash" icon-only label=${t('remove')} full-label=${t('removeOf', { name })}
        ?disabled=${off} data-role=${`gp-remove-${i}`} @click=${() => this.#remove(gp, i)}></cd-button>`}</td>
    </tr>`;
  }

  /** The window's body: the programs to add, and a field for another. @param {Profiles} gp */
  #addBody(gp) {
    const list = this.programs.list();
    const problem = this.typed ? programProblem(this.typed, gp.rows) : '';
    return html`<p class="settings-card-text">${t('addText')}</p>
      <section class="mx-add-group" aria-label=${t('programs')}>
        <h3>${t('programs')}</h3>
        ${list.length ? html`<ul class="mx-add-list" role="list">${repeat(list, (p) => p.exe, (p) => {
          const has = gp.rows.some((r) => sameProgram(r, p.exe));
          return html`<li data-add=${p.exe}>
            <span class="mx-add-text"><span>${p.name}</span><small class="settings-muted">${has ? t('has') : p.exe}</small></span>
            <cd-button small label=${t('add')} full-label=${t('addOne', { name: p.name })} ?disabled=${has || this.changing > 0}
              data-role=${`gp-add-${p.exe}`} @click=${() => this.#add(gp, p.exe, p.name === p.exe ? '' : p.name)}></cd-button>
          </li>`;
        })}</ul>` : html`<p class="settings-muted">${t('noPrograms')}</p>`}
      </section>
      <section class="mx-add-group gp-other" aria-label=${t('other')}>
        <h3>${t('other')}</h3>
        <p class="settings-muted">${t('otherText')}</p>
        <form class="gp-other-row" @submit=${(/** @type {Event} */ e) => {
          e.preventDefault();
          if (this.typed && !programProblem(this.typed, gp.rows)) this.#add(gp, this.typed, '');
        }}>
          <cd-input label=${t('file')} hide-label placeholder=${'aces.exe'} .value=${live(this.typed)} error=${problem} data-role="gp-file"
            @input=${(/** @type {Event} */ e) => { this.typed = String(/** @type {any} */ (e.currentTarget).value ?? ''); this.host.requestUpdate(); }}></cd-input>
          <cd-button small type="submit" label=${t('add')} full-label=${this.typed ? t('addOne', { name: this.typed }) : t('addOther')}
            ?disabled=${!this.typed || !!problem} data-role="gp-add-file"></cd-button>
        </form>
      </section>`;
  }

  /** The tab. */
  render() {
    const gp = this.view();
    if (!gp) return nothing;
    const off = !here();
    const outputs = outputsOf(this.programs.apps).map((d) => ({ value: d.id, label: d.name }));
    const now = gp.enabled ? activeRow(gp) : null;
    const problems = problemsOf(this.gp, true);
    const nowLine = !gp.enabled ? t('off')
      : now === null ? t('noneApplies')
        : t('appliesTo', { name: now < 0 ? t('everythingElse') : rowName(gp.rows[now], this.programs.list()) });
    return html`${card(t('heading'), html`
      ${settingRow({
        id: 'game-profiles-on', heading: t('on'), help: t('onText'),
        content: html`<cd-switch label=${t('on')} hide-label data-role="gp-on" .checked=${live(gp.enabled)} ?disabled=${off}
          @change=${(/** @type {Event} */ e) => {
            const on = /** @type {any} */ (e.currentTarget).checked;
            this.set({ enabled: on }, () => ({ enabled: !on }), 'game-profiles-on', t(on ? 'turnedOn' : 'turnedOff'));
          }}></cd-switch>`,
      })}
      <div class="gp-body" id="setting-game-profiles-table">
        ${gp.how === 'running' ? html`<cd-note text=${t('running')}></cd-note>` : nothing}
        ${gp.effects ? nothing : html`<cd-note tone="warn" text=${t('noEffects')} data-role="gp-no-effects"></cd-note>`}
        ${gp.enabled ? html`<p class="settings-lines" data-role="gp-now"><span class=${`settings-state ${now === null ? '' : 'ok'}`}>${nowLine}</span>
          ${gp.inFront ? html`<span class="settings-muted">${t('inFront', { exe: gp.inFront })}</span>` : nothing}</p>` : nothing}
        <div class="gp-table-wrap">
          <table class="gp-table" aria-label=${t('table')}>
            <thead><tr><th scope="col">${t('program')}</th><th scope="col">${t('headphones')}</th><th scope="col">${t('microphone')}</th>
              <th scope="col">${t('chatmix')}</th><th scope="col">${t('output')}</th><th scope="col"><span class="vh">${t('remove')}</span></th></tr></thead>
            <tbody>
              ${repeat(gp.rows, (r) => programKey(r.program), (r, i) => this.#row(gp, r, i, outputs, now === i, off))}
              ${this.#row(gp, gp.everythingElse, -1, outputs, now === -1, off)}
            </tbody>
          </table>
        </div>
        ${problems.length ? html`<div class="cm-problems" data-role="gp-problems"><b>${t('problems')}</b>
          <ul>${problems.map((p) => html`<li class="settings-warn">${p}</li>`)}</ul></div>` : nothing}
      </div>`, {
        id: 'set-game-profiles', level: 2, help: t('text'),
        actions: html`<cd-button small icon="plus" label=${t('addProgram')} ?disabled=${off || gp.rows.length >= 64} data-role="gp-add"
          @click=${() => { this.adding = true; this.programs.now(); this.host.requestUpdate(); }}></cd-button>`,
      })}
      <cd-dialog wide cls="mx-dialog" heading=${t('addProgram')} ?open=${this.adding} .body=${() => (this.adding ? this.#addBody(gp) : nothing)}
        @close=${(/** @type {Event} */ e) => { if (e.target === e.currentTarget) { this.adding = false; this.host.requestUpdate(); } }}></cd-dialog>`;
  }
}
