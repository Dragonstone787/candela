// @ts-check
// The Wave Link card in a Wave microphone's settings on the Audio page (`/api/wavelink`): Elgato Wave Link sometimes
// leaves its effects dead after sign-in or waking (switched on, doing nothing),
// and Candela re-arms them: off and on again. The card shows where Wave Link can
// run, while its module is on (Modules; without it, one line
// points there): whether Wave Link runs, Re-arm and the setting that
// re-arms by itself, the last re-arm, and the effects by input and channel with
// their switches, each input's and channel's Re-arm choice and its all on / all
// off: a grid (effects as rows, inputs and channels as columns), or a list where
// the card is narrow. Changes from this PC only. Asked again every two seconds
// while shown, every second during a re-arm. What it says is lib/wavelink.js's.

import { html, live, nothing } from '../../base/lit.js';
import { api } from '../../lib/api.js';
import { isObj, uid } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import {
  activityLine, allState, allSwitches, cellName, effectGrid, excludedAfter, lastLine, stateLine, wavelinkConnected, wavelinkOffered,
  wavelinkShown,
} from '../../lib/wavelink.js';
import { poll } from '../../ui.js';
import { toast } from '../../kit/toast.js';
import '../../kit/button.js';
import '../../kit/switch.js';
import { card, settingRow } from '../settings/parts.js';
import { here, save } from '../settings/store.js';

/** @typedef {import('../../lib/wavelink.js').EffectRow} EffectRow */
/** @typedef {import('../../lib/wavelink.js').EffectGroup} EffectGroup */
/** @typedef {import('../../lib/wavelink.js').EffectGrid} EffectGrid */
/** @typedef {import('../../lib/wavelink.js').GridRow} GridRow */
/** @typedef {import('../../lib/wavelink.js').WaveLinkLine} WaveLinkLine */
/** @typedef {import('../../base/lit.js').ReactiveController} ReactiveController */

/** Below this width (px) the effects show as a list instead of the grid. */
const GRID_MIN = 480;

/** The words of the card, in one place for translations; its lines' are lib/wavelink.js's. */
const t = messages('audio.wavelink', {
  title: 'Wave Link',
  hint: 'Experimental',
  intro: 'Elgato Wave Link sometimes leaves its effects dead after sign-in or waking: switched on, but doing nothing. Switching them off and on again brings them back, and Candela can do that for you.',
  // {link}: a link to the module, named Wave Link.
  offer: 'Re-arming Elgato Wave Link’s effects after sign-in and wake comes as a module: turn on {link} on the Modules page and its card shows here.',
  status: 'Status',
  rearm: 'Re-arm',
  rearmText: 'Switches each effect that should be on off and on again, then checks it came back. A hotkey can do it too (Keyboard).',
  rearmButton: 'Re-arm effects',
  rearming: 'Re-arming…',
  notConnected: 'Wave Link isn’t connected',
  couldntRearm: 'Couldn’t re-arm the effects: {why}',
  auto: 'Re-arm effects after sign-in and wake',
  autoText: 'Within two minutes of signing in, waking or Wave Link starting, once Wave Link is ready. Off, only when asked.',
  autoOn: 'Candela re-arms the effects after sign-in and wake',
  autoOff: 'Candela re-arms the effects only when asked',
  effects: 'Effects',
  effectsText: 'Switching one here switches it in Wave Link too, and re-arms keep it that way. With Re-arm off, re-arms leave that input or channel out; its effects still switch here.',
  noEffects: 'Wave Link lists no effects on its channels or inputs.',
  whileRuns: 'Shown while Wave Link runs.',
  allEffects: 'All effects',
  couldntAsk: 'Couldn’t ask about Wave Link: {why}',
  switchedOn: '{name} on',
  switchedOff: '{name} off',
  keepsOn: '{name}: Candela keeps it on',
  keepsOff: '{name}: Candela keeps it off',
  couldntSwitch: 'Couldn’t switch {name}: {why}',
  included: 'Re-arms include {name} again',
  leftOut: 'Re-arms leave {name} out',
  couldntInclude: 'Couldn’t change whether re-arms include {name}: {why}',
  allOn: { one: '{name}: {effect} on', other: '{name}: {n} effects on' },
  allOff: { one: '{name}: {effect} off', other: '{name}: {n} effects off' },
  couldntOn: 'Couldn’t switch {name}’s {effect} on: {why}',
  couldntOff: 'Couldn’t switch {name}’s {effect} off: {why}',
  couldntOnAfter: {
    one: 'Couldn’t switch {name}’s {effect} on (the {n} before it is on): {why}',
    other: 'Couldn’t switch {name}’s {effect} on (the {n} before it are on): {why}',
  },
  couldntOffAfter: {
    one: 'Couldn’t switch {name}’s {effect} off (the {n} before it is off): {why}',
    other: 'Couldn’t switch {name}’s {effect} off (the {n} before it are off): {why}',
  },
  rearmOf: 'Re-arm {name}',
  includes: 'Re-arms include it',
  leaves: 'Re-arms leave it out; its effects still switch here',
  allOf: 'All effects of {name}',
  switchAllOn: 'Switch {name}’s effects on',
  switchAllOff: 'Switch {name}’s effects off',
  effectOf: '{effect}, {name}',
  noteOf: '{effect}, {name}: {note}',
  groupOf: '{name} ({kind})',
  notOnInput: 'Not on this input',
  notOnChannel: 'Not on this channel',
  caption: 'Effects by input and channel',
  effect: 'Effect',
  notes: 'Notes',
});

/** A line of the card: a dot in its colour, the text, and more under it. @param {WaveLinkLine} l */
const line = (l) => html`<span class=${`settings-state ${l.kind || ''}`}>${l.text}</span>${l.detail ? html`<span class="settings-muted">${l.detail}</span>` : nothing}`;

/**
 * The Wave Link card of the Audio page: asks the service while its host is in
 * the page, and renders the card, the line to the module, or nothing where
 * Wave Link can't run.
 * @implements {ReactiveController}
 */
export class WaveLinkCard {
  /** @param {import('../../base/element.js').CdElement} host */
  constructor(host) {
    this.host = host;
    host.addController(this);
    /** `GET /api/wavelink`, or null until it answers. @type {any} */
    this.wl = null;
    /** Why it couldn't be asked, while the card shows. */
    this.error = '';
    /** When to ask again (ms); Infinity where Wave Link can't run, or with an older service. */
    this.nextAt = 0;
    /** A change of the effects on its way: the others wait, and answers between are left out. */
    this.switching = false;
    /**
     * What the switches being changed show meanwhile: an effect's switch by its
     * id, an input's or channel's Re-arm by `rearm:` and its id.
     * @type {Map<string, boolean>}
     */
    this.pending = new Map();
    this.rearming = false;
    /** The setting changes: the answers between don't move its switch. */
    this.autoPending = false;
    /** The effects show as the grid, else as the list. */
    this.asGrid = true;
    /** The prefix of the notes' ids. */
    this.ids = uid('wl');
    /** @type {{ now: () => void } | null} */
    this.refresh = null;
    /** @type {ResizeObserver | null} */
    this.resized = null;
    /** @type {Element | null} */
    this.watched = null;
  }

  hostConnected() {
    this.refresh = poll(() => this.#ask(), 1000, this.host.life);
  }

  hostDisconnected() {
    this.resized?.disconnect();
    this.resized = null;
    this.watched = null;
  }

  /** The effects' box: the grid where it is wide enough. */
  hostUpdated() {
    const box = this.host.querySelector('.wl-effects');
    if (box === this.watched) return;
    this.resized?.disconnect();
    this.watched = box;
    if (!box) return;
    this.resized = new ResizeObserver(() => {
      const wide = (box.clientWidth || GRID_MIN) >= GRID_MIN;
      if (wide !== this.asGrid) {
        this.asGrid = wide;
        this.host.requestUpdate();
      }
    });
    this.resized.observe(box);
  }

  async #ask() {
    if (Date.now() < this.nextAt) return;
    let v;
    try {
      v = await api.get('/api/wavelink');
    } catch (e) {
      // An older service has no Wave Link, and never saw it: nothing to show.
      if (/** @type {any} */ (e).missing) { this.nextAt = Infinity; this.wl = null; this.host.requestUpdate(); return; }
      this.nextAt = Date.now() + 5000;
      this.error = t('couldntAsk', { why: /** @type {any} */ (e).message });
      this.host.requestUpdate();
      return;
    }
    if (!this.host.isConnected) return;
    this.error = '';
    if (!this.switching) this.wl = v;
    // Where Wave Link can't run the card never shows; without its module, now and
    // then (it may be turned on meanwhile).
    this.nextAt = Date.now() + (v?.supported !== true ? Infinity : !wavelinkShown(v) ? 10000 : v.busy ? 900 : 1900);
    this.host.requestUpdate();
  }

  /** The service's answer to a change, as it stands now. @param {unknown} r */
  #took(r) {
    if (isObj(r)) this.wl = r;
    this.host.requestUpdate();
  }

  async #rearm() {
    this.rearming = true;
    this.host.requestUpdate();
    try {
      this.#took(await api.post('/api/wavelink/rearm', {}));
      this.nextAt = 0;
    } catch (e) {
      toast(t('couldntRearm', { why: /** @type {any} */ (e).message }), { kind: 'error' });
    } finally {
      this.rearming = false;
      this.host.requestUpdate();
      this.refresh?.now();
    }
  }

  /** The setting: saved at once, with Undo. @param {boolean} on @param {boolean} [undo] */
  async #setAuto(on, undo = true) {
    const before = this.wl?.auto_rearm !== false;
    this.autoPending = true;
    if (this.wl) this.wl = { ...this.wl, auto_rearm: on };
    this.host.requestUpdate();
    const ok = await save('wavelink-auto', async () => this.#took(await api.patch('/api/wavelink', { auto_rearm: on })), {
      done: t(on ? 'autoOn' : 'autoOff'),
      undo: undo ? () => this.#setAuto(!on, false) : undefined,
    });
    this.autoPending = false;
    if (!ok && this.wl) this.wl = { ...this.wl, auto_rearm: before };
    this.host.requestUpdate();
  }

  /**
   * Runs one change of the effects, the others waiting meanwhile, its switches
   * showing what they change to (`shows`); then draws them as the service has
   * them, or as they were.
   * @param {HTMLElement} control  The switch or the button.
   * @param {[string, boolean][]} shows
   * @param {() => Promise<void>} fn
   */
  async #change(control, shows, fn) {
    this.switching = true;
    for (const [k, v] of shows) this.pending.set(k, v);
    control.setAttribute('aria-busy', 'true');
    this.host.requestUpdate();
    try {
      await fn();
    } finally {
      this.switching = false;
      this.pending.clear();
      control.removeAttribute('aria-busy');
      this.host.requestUpdate();
    }
  }

  /**
   * Switches an effect in Wave Link, and Candela remembers it.
   * @param {EffectRow} row @param {boolean} on @param {HTMLElement} control
   */
  #switchEffect(row, on, control) {
    if (this.switching) { this.host.requestUpdate(); return; }
    this.#change(control, [[row.id, on]], async () => {
      try {
        this.#took(await api.put('/api/wavelink/effect', { ...row.key, on }));
        const said = on === row.on ? (on ? 'keepsOn' : 'keepsOff') : on ? 'switchedOn' : 'switchedOff';
        toast(t(said, { name: row.name }), { kind: 'ok', timeout: 2000 });
      } catch (e) {
        toast(t('couldntSwitch', { name: row.name, why: /** @type {any} */ (e).message }), { kind: 'error' });
      }
    });
  }

  /**
   * An input's or channel's "Re-arm": `PATCH /api/wavelink` with the whole list
   * of those left out.
   * @param {EffectGroup} g @param {boolean} on  Re-arms include it. @param {HTMLElement} control
   */
  #setRearm(g, on, control) {
    if (this.switching) { this.host.requestUpdate(); return; }
    this.#change(control, [[`rearm:${g.id}`, on]], async () => {
      try {
        this.#took(await api.patch('/api/wavelink', { excluded: excludedAfter(this.wl, g.owner, on) }));
        toast(t(on ? 'included' : 'leftOut', { name: g.label }), { kind: 'ok', timeout: 2500 });
      } catch (e) {
        toast(t('couldntInclude', { name: g.label, why: /** @type {any} */ (e).message }), { kind: 'error' });
      }
    });
  }

  /**
   * All on (or, when all are on, all off): every effect of the input or channel
   * that can run, one request each, stopping at the first that fails.
   * @param {EffectGroup} g @param {HTMLElement} control
   */
  #switchAll(g, control) {
    const on = allState(g) !== 'on';
    const todo = allSwitches(g, on);
    if (this.switching || !todo.length) { this.host.requestUpdate(); return; }
    this.#change(control, todo.map((r) => /** @type {[string, boolean]} */ ([r.id, on])), async () => {
      let done = 0;
      try {
        for (const row of todo) {
          this.#took(await api.put('/api/wavelink/effect', { ...row.key, on }));
          done += 1;
        }
        toast(t(on ? 'allOn' : 'allOff', { n: todo.length, name: g.label, effect: todo[0].name }), { kind: 'ok', timeout: 2000 });
      } catch (e) {
        const said = { n: done, name: g.label, effect: todo[done].name, why: /** @type {any} */ (e).message };
        toast(done ? t(on ? 'couldntOnAfter' : 'couldntOffAfter', said) : t(on ? 'couldntOn' : 'couldntOff', said), { kind: 'error' });
      }
    });
  }

  /** An input's or channel's "Re-arm" choice. @param {EffectGroup} g @param {boolean} off  not on this PC */
  #rearmBox(g, off) {
    return html`<input type="checkbox" class="wl-check" .checked=${live(g.rearm)} ?disabled=${off} aria-label=${t('rearmOf', { name: g.label })}
      title=${t(g.rearm ? 'includes' : 'leaves')} data-role=${`wavelink-rearm-${g.id}`}
      @change=${(/** @type {Event} */ e) => { const box = /** @type {HTMLInputElement} */ (e.currentTarget); this.#setRearm(g, box.checked, box); }}>`;
  }

  /**
   * An input's or channel's all on / all off: a checkbox drawn as a switch, half
   * way while some effects are on.
   * @param {EffectGroup} g @param {boolean} usable  Wave Link is connected, on this PC
   */
  #allBox(g, usable) {
    const st = allState(g);
    return html`<input type="checkbox" class="switch" .checked=${live(st === 'on')} .indeterminate=${live(st === 'mixed')} ?disabled=${!usable || st === 'none'}
      aria-label=${t('allOf', { name: g.label })} title=${t(st === 'on' ? 'switchAllOff' : 'switchAllOn', { name: g.label })}
      data-role=${`wavelink-all-${g.id}`} @change=${(/** @type {Event} */ e) => this.#switchAll(g, /** @type {HTMLElement} */ (e.currentTarget))}>`;
  }

  /**
   * An effect's switch, named with its input or channel.
   * @param {EffectRow} r @param {EffectGroup} g @param {boolean} usable @param {string} [note]  the id of its note
   */
  #effectSwitch(r, g, usable, note = '') {
    return html`<input type="checkbox" class="switch" role="switch" .checked=${live(r.on)} ?disabled=${!usable || !r.supported}
      aria-label=${t('effectOf', { effect: r.name, name: g.label })} aria-describedby=${note || nothing} data-role=${`wavelink-${r.id}`}
      @change=${(/** @type {Event} */ e) => { const box = /** @type {HTMLInputElement} */ (e.currentTarget); this.#switchEffect(r, box.checked, box); }}>`;
  }

  /** The button that keeps Wave Link's switch as it is ("Keep it off", "Re-arm it too"). @param {EffectRow} r @param {boolean} usable */
  #keepButton(r, usable) {
    return r.keep ? html`<cd-button small ghost label=${r.keep} ?disabled=${!usable}
      @click=${(/** @type {Event} */ e) => this.#switchEffect(r, r.on, /** @type {HTMLElement} */ (e.currentTarget))}></cd-button>` : nothing;
  }

  /**
   * The list: each input and channel with its choices and its effects (narrow cards).
   * @param {EffectGroup} g @param {boolean} usable @param {boolean} choice  the service takes the "Re-arm" choice @param {boolean} off
   */
  #group(g, usable, choice, off) {
    return html`<section class="wl-group" aria-label=${t('groupOf', { name: g.name, kind: g.kind })}>
      <div class="wl-head"><h3>${g.name}</h3><span class="settings-muted">${g.kind}</span></div>
      <div class="wl-tools">
        ${choice ? html`<label class="wl-tool">${this.#rearmBox(g, off)}<span>${t('rearm')}</span></label>` : nothing}
        <label class="wl-tool">${this.#allBox(g, usable)}<span>${t('allEffects')}</span></label>
      </div>
      ${g.effects.map((r) => html`<div class="wl-effect">
        <label class="switch-row">${this.#effectSwitch(r, g, usable)}<span>${r.name}</span></label>
        ${r.note ? html`<p class=${`wl-note${r.supported ? '' : ' warn'}`}>${r.note}${r.keep ? html` ${this.#keepButton(r, usable)}` : nothing}</p>` : nothing}
      </div>`)}
    </section>`;
  }

  /**
   * The grid: the effects as rows, the inputs (under their devices) and then the
   * channels as columns, a switch where the effect is there; above them each
   * column's "Re-arm" and all on / all off. Notes are numbered marks, written out
   * (with their buttons) under the grid.
   * @param {EffectGrid} grid @param {boolean} usable @param {boolean} off
   */
  #grid(grid, usable, off) {
    const { heads, columns, rows } = grid;
    const two = heads.some((hd) => !hd.merged);
    /** @type {unknown[]} */
    const notes = [];
    const cell = (/** @type {GridRow} */ row, /** @type {number} */ col) => {
      const c = columns[col], r = row.cells[col];
      if (!r) return html`<td class="wl-none"><span class="vh">${t(c.type === 'input' ? 'notOnInput' : 'notOnChannel')}</span></td>`;
      const own = cellName(row, r);
      let id = '';
      if (r.note) {
        id = `${this.ids}-note-${notes.length + 1}`;
        notes.push(html`<li><span id=${id}>${t('noteOf', { effect: r.name, name: c.label, note: r.note })}</span>${r.keep ? html` ${this.#keepButton(r, usable)}` : nothing}</li>`);
      }
      return html`<td><span class="wl-cell">${this.#effectSwitch(r, c, usable, id)}${own ? html`<small class="wl-own">${own}</small>` : nothing}${id
        ? html`<sup class=${`wl-mark${r.supported ? '' : ' warn'}`} title=${r.note || ''} aria-hidden="true">${notes.length}</sup>` : nothing}</span></td>`;
    };
    const columnHead = (/** @type {EffectGroup} */ c, /** @type {number} */ span) => html`<th scope="col" rowspan=${span > 1 ? String(span) : nothing}
      title=${c.kind}>${c.name}</th>`;
    let at = 0;
    /** @type {unknown[]} */
    const top = [];
    /** @type {unknown[]} */
    const below = [];
    for (const hd of heads) {
      if (hd.merged) top.push(columnHead(columns[at], two ? 2 : 1));
      else {
        top.push(html`<th scope="colgroup" colspan=${String(hd.span)} class="wl-over">${hd.name}</th>`);
        below.push(...columns.slice(at, at + hd.span).map((c) => columnHead(c, 1)));
      }
      at += hd.span;
    }
    // The rows first: their notes are numbered in that order.
    const body = rows.map((row) => html`<tr><th scope="row">${row.name}</th>${columns.map((_, col) => cell(row, col))}</tr>`);
    return html`<div class="wl-grid-wrap"><table class="wl-grid">
        <caption class="vh">${t('caption')}</caption>
        <colgroup><col></colgroup>${heads.map((hd) => html`<colgroup span=${String(hd.span)}></colgroup>`)}
        <thead>
          <tr><th scope="col" rowspan=${two ? '2' : nothing} class="wl-corner">${t('effect')}</th>${top}</tr>
          ${two ? html`<tr>${below}</tr>` : nothing}
        </thead>
        <tbody class="wl-tools-rows">
          ${grid.choice ? html`<tr><th scope="row">${t('rearm')}</th>${columns.map((c) => html`<td>${this.#rearmBox(c, off)}</td>`)}</tr>` : nothing}
          <tr><th scope="row">${t('allEffects')}</th>${columns.map((c) => html`<td>${this.#allBox(c, usable)}</td>`)}</tr>
        </tbody>
        <tbody>${body}</tbody>
      </table></div>
      ${notes.length ? html`<ol class="wl-notes" aria-label=${t('notes')}>${notes}</ol>` : nothing}`;
  }

  /** The effects, as the grid or the list. @param {boolean} usable @param {boolean} off */
  #effects(usable, off) {
    const grid = effectGrid(this.wl);
    // The switches being changed show what they change to.
    for (const g of grid.columns) {
      if (this.pending.has(`rearm:${g.id}`)) g.rearm = /** @type {boolean} */ (this.pending.get(`rearm:${g.id}`));
      for (const r of g.effects) if (this.pending.has(r.id)) r.on = /** @type {boolean} */ (this.pending.get(r.id));
    }
    if (!grid.columns.length) return html`<p class="settings-muted">${t(usable ? 'noEffects' : 'whileRuns')}</p>`;
    if (this.asGrid) return this.#grid(grid, usable, off);
    return html`<div class="wl-groups">${grid.columns.map((g) => this.#group(g, usable, grid.choice, off))}</div>`;
  }

  /** The card, the line to the module, or nothing. */
  render() {
    const wl = this.wl;
    if (wavelinkOffered(wl)) {
      const [before, after = ''] = t('offer').split('{link}');
      return card(t('title'), html`<p class="settings-card-text">${before}<a href="#/modules/wavelink">${t('title')}</a>${after}</p>`,
        { hint: t('hint'), id: 'set-wavelink', level: 2 });
    }
    if (!wavelinkShown(wl)) return nothing;
    const connected = wavelinkConnected(wl);
    const off = !here();
    const usable = connected && !off;
    const activity = activityLine(wl);
    return card(t('title'), html`
      ${settingRow({
        id: 'wavelink-status', heading: t('status'), anywhere: true,
        description: html`<span class="settings-lines">${this.error ? html`<span class="settings-warn">${this.error}</span>` : line(stateLine(wl))}</span>`,
      })}
      ${settingRow({
        id: 'wavelink-rearm', heading: t('rearm'), help: t('rearmText'),
        content: html`<cd-button small icon="refresh" label=${t('rearmButton')} busy-label=${t('rearming')} data-role="wavelink-rearm"
          ?disabled=${!usable || wl.busy === 'rearming'} ?busy=${this.rearming} title=${connected ? nothing : t('notConnected')}
          @click=${() => this.#rearm()}></cd-button>`,
        below: html`<span class="settings-lines wl-activity">${activity ? line(activity) : nothing}${line(lastLine(wl))}</span>`,
      })}
      ${settingRow({
        id: 'wavelink-auto', heading: t('auto'), help: t('autoText'),
        content: html`<cd-switch label=${t('auto')} hide-label data-role="wavelink-auto" .checked=${live(wl.auto_rearm !== false)} ?disabled=${off || this.autoPending}
          @change=${(/** @type {Event} */ e) => this.#setAuto(/** @type {any} */ (e.currentTarget).checked)}></cd-switch>`,
      })}
      ${settingRow({
        id: 'wavelink-effects', heading: t('effects'), help: t('effectsText'), stack: true,
        below: html`<div class="wl-effects">${this.#effects(usable, off)}</div>`,
      })}`, { hint: t('hint'), help: t('intro'), id: 'set-wavelink', level: 2 });
  }
}
