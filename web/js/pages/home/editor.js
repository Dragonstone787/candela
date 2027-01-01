// @ts-check
// Home's edit mode (docs/develop/website.md, "Home"), loaded when Edit or "+ New"
// is pressed: the edit bar (the dashboard's name, Undo and Redo, Add a section,
// Load default, the tab's menu, Cancel and Done), each section's title and menu, each card's
// tools (a handle to drag it or pick it up with the keyboard, move earlier and
// later, its size, remove) and the catalogue of cards in a sheet.
//
// The editor keeps a draft of every dashboard (so a new tab, a name and the
// order of the tabs are part of it) and its steps for Undo and Redo; Done saves
// the draft (`PUT /api/dashboards`) and its toast's Undo brings back what was
// saved before, as Settings' changes do. Cancel drops it.

import { html, nothing } from '../../base/lit.js';
import { icon } from '../../base/element.js';
import { store } from '../../core.js';
import { deviceLedCount } from '../../data.js';
import { formatNumber, messages } from '../../lib/i18n.js';
import { confirmDialog, openDialog } from '../../kit/dialog.js';
import { toast } from '../../kit/toast.js';
import '../../kit/help.js';
import '../../kit/input.js';
import '../../kit/menu.js';
import '../../kit/segmented.js';
import '../../kit/sheet.js';
import { FRIENDLY } from './hardware.js';
import { saveBoards } from './boards.js';
import {
  LIMITS, OVERVIEW, SIZES, autoOverview, available, cardIds, copy, findCard, freeId, moveCard, overview, sameSize, sizesFor, slug, stepCard,
} from './model.js';

const t = messages('home.edit', {
  editing: 'Editing “{name}”',
  name: 'Name of the dashboard',
  hintLabel: 'How to move cards',
  hint: 'Drag cards by their handle, or move them with the keyboard: Enter on the handle picks a card up, the arrow keys move it, Enter drops it and Escape puts it back.',
  undo: 'Undo',
  redo: 'Redo',
  addSection: 'Add a section',
  more: 'More for this dashboard',
  moveTabLeft: 'Move the tab left',
  moveTabRight: 'Move the tab right',
  delete: 'Delete the dashboard',
  loadDefault: 'Load default',
  defaultLoaded: 'The default cards are here now',
  cancel: 'Cancel',
  done: 'Done',
  saving: 'Saving…',
  saved: 'Dashboard “{name}” saved',
  deleted: 'Dashboard “{name}” deleted',
  undone: 'Dashboard changes undone',
  notSaved: 'Not saved: {why}',
  deleteHeading: 'Delete “{name}”?',
  deleteText: 'The dashboard and its cards go. Undo in the message that follows brings it back.',
  sectionTitle: 'Section title',
  sectionUntitled: 'Untitled section',
  sectionMore: 'More for the section “{name}”',
  width: 'Width',
  narrow: 'Narrow: 2 tracks',
  wide: 'Wide: 4 tracks',
  shows: 'Shows',
  always: 'Always',
  game: 'While a game runs',
  alert: 'While an alert is on',
  sectionUp: 'Move the section up',
  sectionDown: 'Move the section down',
  sectionRemove: 'Remove the section',
  newSection: 'New section',
  addCard: 'Add a card',
  handle: 'Move {name}',
  earlier: 'Move {name} earlier',
  later: 'Move {name} later',
  size: 'Size of {name}: {size}',
  remove: 'Remove {name}',
  small: 'Small',
  tall: 'Tall',
  wideSize: 'Wide',
  large: 'Large',
  full: 'Full width',
  picked: 'Picked up {name}: {where}. The arrow keys move it, Enter drops it, Escape puts it back.',
  where: 'card {n} of {of} in {section}',
  moved: '{where}',
  dropped: 'Dropped {name}: {where}',
  putBack: 'Put {name} back where it was',
  atStart: '{name} is the first card already',
  atEnd: '{name} is the last card already',
  added: 'Added {name}',
  removed: 'Removed {name}',
  resized: '{name} is {size} now',
  undoneStep: 'Undone',
  redoneStep: 'Done again',
  tooMany: 'A dashboard holds at most {n} cards, and a section {m}.',
  tooManySections: 'A dashboard holds at most {n} sections.',
  pickerHeading: 'Add a card',
  pickerFor: 'Adds to “{section}”',
  noDataHere: 'No data on this PC',
  gNow: 'Now',
  gSystem: 'System',
  gCooling: 'Cooling',
  gGpu: 'Graphics card',
  gLighting: 'Lighting',
  gSensors: 'Any sensor',
  findSensor: 'Find a sensor',
  findPlaceholder: 'Name, hardware or kind',
  noSensors: 'No sensor matches.',
  moreSensors: '{n} more: narrow the search.',
  cAlerts: 'Alerts on now and what happened, newest first',
  cCpuTemp: 'CPU temperature', cCpuTempSub: 'Gauge with the warning and the limit',
  cCpuLoad: 'CPU load', cCpuLoadSub: 'With the effective clock and a sparkline',
  cGpuTemp: 'GPU temperature', cGpuTempSub: 'Gauge with the hot spot',
  cCoolant: 'Coolant', cCoolantSub: 'With the safety limit',
  cMemory: 'Memory', cMemorySub: 'Used of all',
  cWholePc: 'Whole PC power', cWholePcSub: 'Processor, graphics card and the rest, estimated',
  cFans: 'Fans', cFansSub: 'Every fan and pump: speed and duty',
  cPump: 'Pump', cPumpOf: 'Pump · {device}', cPumpSub: 'Its speed and duty',
  cGpuFans: 'GPU fans', cGpuFansSub: 'The graphics card’s fans',
  cCurve: 'Cooling preset', cCurveSub: 'Quiet, Balanced, Performance for every fan',
  cPower: 'Board power', cPowerSub: 'The graphics card’s draw and its limit',
  cClock: 'Core clock', cClockSub: 'With the memory clock',
  cPins: 'Connector pins', cPinsSub: '12V-2x6 current per pin',
  cPreset: 'Graphics preset', cPresetSub: 'The graphics card’s presets',
  cEffect: 'Lighting effect', cEffectSub: 'The running effect and its colours',
  cDeviceSub: 'Drawing with live LEDs, and its switch',
  noDevices: 'No lighting devices are connected.',
  newHeading: 'New dashboard',
  newName: 'Name',
  newDefault: 'Dashboard {n}',
  newStart: 'Start with',
  newEmpty: 'Nothing',
  newFromDefault: 'The default',
  newCopy: 'A copy of “{name}”',
  create: 'Create',
});

/** @typedef {import('./model.js').Dashboard} Dashboard */
/** @typedef {import('./model.js').Card} Card */
/** @typedef {import('./model.js').Section} Section */
/** @typedef {import('./model.js').Size} Size */
/** @typedef {{ type: Card['type'], reading?: string, name: string, sub: string }} Pick */

/** The page the editor works for (home.js), as far as it needs it. */
/**
 * @typedef {HTMLElement & {
 *   data: import('./live.js').HomeLive | null,
 *   hardware: import('./model.js').Hardware,
 *   boardList: Dashboard[],
 *   board: Dashboard,
 *   life: AbortSignal,
 *   updateComplete: Promise<boolean>,
 *   requestUpdate(): void,
 *   cardName(c: Card): string,
 *   endEdit(id?: string): void,
 * }} Page
 */

/** A size's name: "Large · 2 × 2". @param {Size} s */
export function sizeName([w, h]) {
  const named = { '1x1': t('small'), '1x2': t('tall'), '2x1': t('wideSize'), '2x2': t('large') }[`${w}x${h}`];
  if (w === 'full') return `${t('full')} · ${h}`;
  return named ? `${named} · ${w} × ${h}` : `${w} × ${h}`;
}

/** The dashboard to edit: the automatic Overview becomes sections that can be changed. @param {Dashboard} d @param {Page} page */
const editable = (d, page) => (d.auto ? { id: d.id, name: d.name, sections: copy(overview(page.hardware).sections) } : copy(d));

export class HomeEditor {
  /**
   * @param {Page} page
   * @param {Dashboard[]} list  Every dashboard, the one to edit among them.
   * @param {string} id  The one to edit.
   * @param {boolean} isNew  It was just made ("+ New"): Cancel drops it.
   */
  constructor(page, list, id, isNew) {
    this.page = page;
    this.id = id;
    this.isNew = isNew;
    /** @type {Dashboard[]} */
    this.list = list.map((d) => (d.id === id ? editable(d, page) : copy(d)));
    /** The dashboards as they were (a new one without it): Done saves only what changed since. @type {Dashboard[]} */
    this.start = list.filter((d) => !isNew || d.id !== id).map(copy);
    /** The draft as it started: Done without a change saves nothing. */
    this.first = JSON.stringify(this.list);
    /** @type {Dashboard[][]} */
    this.past = [];
    /** @type {Dashboard[][]} */
    this.future = [];
    /** The default sections as they were loaded last, as text: the Overview with just those is the automatic one again. */
    this.loaded = '';
    /** The card picked up with the keyboard, and the draft before. @type {{ id: string, before: Dashboard[] } | null} */
    this.picked = null;
    /** The card catalogue: open, for which section, the sensor search. */
    this.picker = { open: false, section: 0, query: '' };
    /** What screen readers are told now. */
    this.said = '';
    this.saving = false;
    /** A card picked up with the keyboard is on its way: its handle loses the focus for a moment. */
    this.moving = false;
    this.ended = new AbortController();
    const signal = AbortSignal.any([this.ended.signal, page.life]);
    addEventListener('keydown', (e) => this.#keys(e), { signal });
    page.addEventListener('pointerdown', (e) => this.#down(e), { signal });
  }

  /** The dashboard being edited. */
  get board() {
    return /** @type {Dashboard} */ (this.list.find((d) => d.id === this.id));
  }

  /** Whether Done would save anything. */
  changed() {
    return this.isNew || JSON.stringify(this.list) !== this.first || (this.#edited() && this.#automatic(this.board));
  }

  /** Renders the page again. */
  render() {
    this.page.requestUpdate();
  }

  /** Tells screen readers. @param {string} text */
  say(text) {
    // The same words twice are still read: a space more makes them new.
    this.said = text === this.said.trim() ? `${text} ` : text;
    this.render();
  }

  /**
   * One step of editing: `fn` changes the draft's dashboard (and the list);
   * Undo goes back to before. Nothing happens when nothing changed.
   * @param {(board: Dashboard, list: Dashboard[]) => void} fn
   */
  change(fn) {
    const before = copy(this.list);
    fn(this.board, this.list);
    if (JSON.stringify(before) === JSON.stringify(this.list)) return false;
    this.past.push(before);
    if (this.past.length > 75) this.past.shift();
    this.future = [];
    this.render();
    return true;
  }

  undo() {
    const prev = this.past.pop();
    if (!prev) return;
    this.future.push(copy(this.list));
    this.list = prev;
    this.say(t('undoneStep'));
  }

  redo() {
    const next = this.future.pop();
    if (!next) return;
    this.past.push(copy(this.list));
    this.list = next;
    this.say(t('redoneStep'));
  }

  /** Whether this is the Overview, saved with cards of its own. */
  #edited() {
    return this.id === OVERVIEW && !this.page.boardList.find((d) => d.id === OVERVIEW)?.auto;
  }

  /** Whether `d` is the Overview as "Load default" made it: saved as the automatic one, which follows the hardware. @param {Dashboard} d */
  #automatic(d) {
    return d.id === OVERVIEW && d.name === autoOverview().name && JSON.stringify(d.sections) === this.loaded;
  }

  /** Whether "Load default" would change something. */
  #canLoad() {
    return JSON.stringify(this.board.sections) !== JSON.stringify(this.#default()) || (this.#edited() && !this.#automatic(this.board));
  }

  /** The sections the automatic Overview has now, from what this PC has. */
  #default() {
    return copy(overview(this.page.hardware).sections);
  }

  /** Puts the default sections and cards in this dashboard's place: one step of Undo. */
  #loadDefault() {
    const sections = this.#default();
    this.loaded = JSON.stringify(sections);
    this.change((b) => {
      b.sections = sections;
      if (b.id === OVERVIEW) b.name = autoOverview().name;
    });
    this.say(t('defaultLoaded'));
  }

  /** Ends edit mode (its listeners too). */
  #end() {
    this.ended.abort();
  }

  /** Saves the draft, with Undo in the toast that says so. */
  async done() {
    if (this.saving) return;
    if (this.picked) this.#drop();
    if (!this.changed()) {
      this.#end();
      this.page.endEdit(this.id);
      return;
    }
    // Only this dashboard (and the tabs' order, when moved) goes into those there are now.
    const from = this.start;
    const { name } = this.board;
    const saved = this.list.map((d) => (this.#automatic(d) ? autoOverview() : copy(d)));
    this.saving = true;
    this.render();
    try {
      await saveBoards(saved, from);
    } catch (e) {
      this.saving = false;
      this.render();
      toast(t('notSaved', { why: /** @type {any} */ (e)?.message || String(e) }), { kind: 'error' });
      return;
    }
    this.#end();
    this.page.endEdit(this.id);
    toast(t('saved', { name }), { kind: 'ok', undo: () => restore(from, saved) });
  }

  /** Drops the draft. */
  cancel() {
    this.#end();
    this.page.endEdit();
  }

  /** Deletes the dashboard (saved at once). The Overview is always there. */
  async #remove() {
    const saved = copy(this.page.boardList);
    const name = this.board.name;
    if (this.isNew) { this.cancel(); return; }
    if (!await confirmDialog({ heading: t('deleteHeading', { name }), message: t('deleteText') })) return;
    const next = saved.filter((d) => d.id !== this.id);
    try {
      await saveBoards(next, saved);
    } catch (e) {
      toast(t('notSaved', { why: /** @type {any} */ (e)?.message || String(e) }), { kind: 'error' });
      return;
    }
    this.#end();
    this.page.endEdit(OVERVIEW);
    toast(t('deleted', { name }), { kind: 'ok', undo: () => restore(saved, next) });
  }

  /** Moves the tab one place (the Overview stays first). @param {-1 | 1} step */
  #moveTab(step) {
    this.change((_, list) => {
      const at = list.findIndex((d) => d.id === this.id);
      const to = at + step;
      if (at < 1 || to < 1 || to >= list.length) return;
      list.splice(to, 0, ...list.splice(at, 1));
    });
  }

  /** @param {KeyboardEvent} e */
  #keys(e) {
    const target = /** @type {HTMLElement} */ (e.target);
    if (target.closest?.('input, textarea, [contenteditable="true"]')) return;
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
    const k = e.key.toLowerCase();
    if (k === 'z' && !e.shiftKey) { e.preventDefault(); this.undo(); }
    else if (k === 'y' || (k === 'z' && e.shiftKey)) { e.preventDefault(); this.redo(); }
  }

  /* ─── The edit bar ─── */

  bar() {
    const b = this.board;
    const at = this.list.findIndex((d) => d.id === this.id);
    /** @type {import('../../kit/menu.js').MenuItem[]} */
    const items = [
      { label: t('moveTabLeft'), icon: 'up', disabled: at <= 1, run: () => this.#moveTab(-1) },
      { label: t('moveTabRight'), icon: 'down', disabled: at < 1 || at >= this.list.length - 1, run: () => this.#moveTab(1) },
      { separator: true },
      { label: t('delete'), icon: 'trash', danger: true, run: () => { void this.#remove(); } },
    ];
    return html`<div class="home-editbar" role="region" aria-label=${t('editing', { name: b.name })}>
      <cd-input class="home-edit-name" label=${t('name')} hide-label maxlength=${LIMITS.name} .value=${b.name}
        @change=${(/** @type {Event} */ e) => {
          const v = String(/** @type {any} */ (e.currentTarget).value ?? '').trim();
          if (v) this.change((d) => { d.name = v; });
          else this.render();
        }}></cd-input>
      <p class="vh" id="home-move-help">${t('hint')}</p>
      <cd-help class="home-edit-help" label=${t('hintLabel')} text=${t('hint')}></cd-help>
      <div class="home-edit-acts">
        <cd-button small icon="undo" label=${t('undo')} ?disabled=${!this.past.length} @click=${() => this.undo()}></cd-button>
        <cd-button small ghost icon="redo" label=${t('redo')} ?disabled=${!this.future.length} @click=${() => this.redo()}></cd-button>
        <cd-button small ghost icon="plus" label=${t('addSection')} ?disabled=${b.sections.length >= LIMITS.sections} @click=${() => this.#addSection()}></cd-button>
        <cd-button class="home-load-default" small ghost icon="reset" label=${t('loadDefault')} ?disabled=${!this.#canLoad()} @click=${() => this.#loadDefault()}></cd-button>
        ${this.id === OVERVIEW ? nothing : html`<cd-menu label=${t('more')} placement="bottom-end" .items=${items}><cd-button small ghost icon-only icon="more" label=${t('more')}></cd-button></cd-menu>`}
        <span class="home-edit-gap"></span>
        <cd-button small label=${t('cancel')} ?disabled=${this.saving} @click=${() => this.cancel()}></cd-button>
        <cd-button small primary icon="check" label=${t('done')} ?busy=${this.saving} busy-label=${t('saving')} @click=${() => this.done()}></cd-button>
      </div>
      <div class="vh" aria-live="assertive" aria-atomic="true">${this.said}</div>
    </div>`;
  }

  /* ─── Sections ─── */

  #addSection() {
    if (this.board.sections.length >= LIMITS.sections) { toast(t('tooManySections', { n: LIMITS.sections }), { kind: 'warn' }); return; }
    let id = '';
    this.change((b) => {
      id = freeId('section', new Set(b.sections.map((s) => s.id)));
      b.sections.push({ id, title: t('newSection'), span: 2, show: 'always', cards: [] });
    });
    void this.#focus(`.home-sec[data-id="${CSS.escape(id)}"] .home-sec-title`);
  }

  /** @param {Section} s @param {number} i */
  sectionHead(s, i) {
    const n = this.board.sections.length;
    const name = s.title || t('sectionUntitled');
    /** @param {Partial<Section>} patch */
    const set = (patch) => this.change((b) => { Object.assign(b.sections[i], patch); });
    /** @type {import('../../kit/menu.js').MenuItem[]} */
    const items = [
      { group: t('width') },
      { label: t('narrow'), radio: true, checked: s.span === 2, run: () => set({ span: 2 }) },
      { label: t('wide'), radio: true, checked: s.span === 4, run: () => set({ span: 4 }) },
      { group: t('shows') },
      ...(/** @type {const} */ (['always', 'game', 'alert'])).map((v) => ({ label: t(v), radio: true, checked: s.show === v, run: () => set({ show: v }) })),
      { separator: true },
      { label: t('sectionUp'), icon: 'up', disabled: i === 0, run: () => this.#moveSection(i, -1) },
      { label: t('sectionDown'), icon: 'down', disabled: i >= n - 1, run: () => this.#moveSection(i, 1) },
      { separator: true },
      { label: t('sectionRemove'), icon: 'trash', danger: true, run: () => this.#removeSection(i) },
    ];
    return html`<div class="home-sec-head home-sec-edit">
      <h2 class="vh" id=${`home-sec-${s.id}`}>${name}</h2>
      <cd-input class="home-sec-title" label=${t('sectionTitle')} hide-label placeholder=${t('sectionUntitled')} maxlength=${LIMITS.name} .value=${s.title}
        @change=${(/** @type {Event} */ e) => set({ title: String(/** @type {any} */ (e.currentTarget).value ?? '').trim() })}></cd-input>
      <cd-menu label=${t('sectionMore', { name })} placement="bottom-end" .items=${items}>
        <cd-button small ghost icon-only icon="more" label=${t('sectionMore', { name })}></cd-button>
      </cd-menu>
    </div>`;
  }

  /** @param {number} i @param {-1 | 1} step */
  #moveSection(i, step) {
    const id = this.board.sections[i]?.id;
    this.change((b) => {
      const to = i + step;
      if (to < 0 || to >= b.sections.length) return;
      b.sections.splice(to, 0, ...b.sections.splice(i, 1));
    });
    if (id) void this.#focus(`.home-sec[data-id="${CSS.escape(id)}"] .home-sec-edit cd-button`);
  }

  /** @param {number} i */
  #removeSection(i) {
    const name = this.board.sections[i]?.title || t('sectionUntitled');
    this.change((b) => { b.sections.splice(i, 1); });
    this.say(t('removed', { name }));
  }

  /** The "Add a card" slot under a section's cards. @param {number} i */
  addSlot(i) {
    return html`<button type="button" class="home-add-slot" data-section=${i} @click=${() => this.openPicker(i)}>
      ${icon('plus')}<span>${t('addCard')}</span></button>`;
  }

  /* ─── Cards ─── */

  /** Each card's tools in edit mode. @param {Card} c @param {number} si @param {number} ci */
  cardTools(c, si, ci) {
    const b = this.board;
    const name = this.page.cardName(c);
    const sizes = sizesFor(c);
    const size = /** @type {Size} */ ([c.w, c.h]);
    const first = si === 0 && ci === 0;
    const last = si === b.sections.length - 1 && ci === b.sections[si].cards.length - 1;
    const picked = this.picked?.id === c.id;
    return html`<div class="home-tools">
      <button type="button" class="home-grip" data-act="grip" aria-label=${t('handle', { name })} aria-describedby="home-move-help"
        aria-pressed=${picked ? 'true' : 'false'} title=${t('handle', { name })}
        @keydown=${(/** @type {KeyboardEvent} */ e) => this.#gripKey(e, c)} @blur=${() => { if (this.picked?.id === c.id && !this.moving) this.#drop(); }}>${icon('grip')}</button>
      <span class="home-tools-gap"></span>
      <cd-button data-act="earlier" small ghost icon-only icon="up" label=${t('earlier', { name })} ?disabled=${first} @click=${() => this.#step(c.id, -1, 'earlier')}></cd-button>
      <cd-button data-act="later" small ghost icon-only icon="down" label=${t('later', { name })} ?disabled=${last} @click=${() => this.#step(c.id, 1, 'later')}></cd-button>
      <cd-menu label=${t('size', { name, size: sizeName(size) })} placement="bottom-end"
        .items=${sizes.map((s) => ({ label: sizeName(s), radio: true, checked: sameSize(s, size), run: () => this.#resize(c.id, s) }))}>
        <cd-button data-act="size" small ghost icon-only icon="fit" label=${t('size', { name, size: sizeName(size) })} ?disabled=${sizes.length < 2}></cd-button>
      </cd-menu>
      <cd-button data-act="remove" small ghost icon-only icon="trash" label=${t('remove', { name })} @click=${() => this.#removeCard(c.id)}></cd-button>
    </div>`;
  }

  /** Where a card is, for screen readers: "card 2 of 6 in System". @param {string} id */
  #where(id) {
    const b = this.board;
    const at = findCard(b, id);
    if (!at) return '';
    const s = b.sections[at.s];
    return t('where', { n: at.c + 1, of: s.cards.length, section: s.title || t('sectionUntitled') });
  }

  /** @param {string} id */
  #cardName(id) {
    const at = findCard(this.board, id);
    return at ? this.page.cardName(this.board.sections[at.s].cards[at.c]) : '';
  }

  /** One step earlier or later, by the buttons (one step of Undo). @param {string} id @param {-1 | 1} step @param {string} act */
  #step(id, step, act) {
    const moved = this.change((b) => {
      const at = findCard(b, id);
      const to = at && stepCard(b, at, step);
      if (at && to) moveCard(b, at, to);
    });
    if (moved) this.say(t('moved', { where: this.#where(id) }));
    void this.#focusCard(id, act);
  }

  /** @param {string} id @param {Size} s */
  #resize(id, [w, h]) {
    this.change((b) => {
      const at = findCard(b, id);
      if (!at) return;
      Object.assign(b.sections[at.s].cards[at.c], { w, h });
    });
    this.say(t('resized', { name: this.#cardName(id), size: sizeName([w, h]) }));
    void this.#focusCard(id, 'size');
  }

  /** @param {string} id */
  #removeCard(id) {
    const name = this.#cardName(id);
    const b = this.board;
    const at = findCard(b, id);
    if (!at) return;
    // The focus goes to the card after, else before, else the section's "Add a card".
    const cards = b.sections[at.s].cards;
    const next = cards[at.c + 1]?.id ?? cards[at.c - 1]?.id;
    this.change((d) => { d.sections[at.s].cards.splice(at.c, 1); });
    this.say(t('removed', { name }));
    if (next) void this.#focusCard(next, 'remove');
    else void this.#focus(`.home-add-slot[data-section="${at.s}"]`);
  }

  /** Focuses `sel` once the page has rendered. @param {string} sel */
  async #focus(sel) {
    await this.page.updateComplete;
    const el = /** @type {HTMLElement | null} */ (this.page.querySelector(sel));
    if (el && 'updateComplete' in el) await /** @type {any} */ (el).updateComplete;
    const target = /** @type {HTMLElement | null} */ (el?.matches('input, button') ? el : el?.querySelector('input, button') ?? null);
    if (target && !(/** @type {any} */ (target).disabled)) target.focus();
  }

  /** Focuses one of a card's tools (its handle when that one is disabled now). @param {string} id @param {string} act */
  async #focusCard(id, act) {
    await this.page.updateComplete;
    const card = this.page.querySelector(`.home-card[data-key="${CSS.escape(id)}"]`);
    const host = card?.querySelector(`[data-act="${act}"]`);
    if (host && 'updateComplete' in host) await /** @type {any} */ (host).updateComplete;
    this.moving = false;
    if (!card) return;
    const want = /** @type {HTMLElement | null} */ (card.querySelector(`[data-act="${act}"]:not([disabled]) button, button[data-act="${act}"]`));
    (want ?? /** @type {HTMLElement | null} */ (card.querySelector('.home-grip')))?.focus();
  }

  /* ─── With the keyboard: Enter picks up, the arrows move, Enter drops, Escape puts back ─── */

  /** @param {KeyboardEvent} e @param {Card} c */
  #gripKey(e, c) {
    const k = e.key;
    if (!this.picked) {
      if (k === 'Enter' || k === ' ') {
        e.preventDefault();
        this.picked = { id: c.id, before: copy(this.list) };
        this.say(t('picked', { name: this.page.cardName(c), where: this.#where(c.id) }));
      }
      return;
    }
    if (this.picked.id !== c.id) return;
    if (k === 'Enter' || k === ' ') { e.preventDefault(); this.#drop(); return; }
    if (k === 'Escape') { e.preventDefault(); e.stopPropagation(); this.#putBack(); return; }
    const step = /** @type {-1 | 1 | undefined} */ ({ ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[k]);
    if (!step) return;
    e.preventDefault();
    const b = this.board;
    const at = findCard(b, c.id);
    const to = at && stepCard(b, at, step);
    if (!at || !to) {
      this.say(t(step < 0 ? 'atStart' : 'atEnd', { name: this.page.cardName(c) }));
      return;
    }
    this.moving = true;
    moveCard(b, at, to);
    this.say(t('moved', { where: this.#where(c.id) }));
    void this.#focusCard(c.id, 'grip');
  }

  /** Drops the card picked up: one step of Undo. */
  #drop() {
    const p = this.picked;
    if (!p) return;
    this.picked = null;
    if (JSON.stringify(p.before) !== JSON.stringify(this.list)) {
      this.past.push(p.before);
      if (this.past.length > 75) this.past.shift();
      this.future = [];
    }
    this.say(t('dropped', { name: this.#cardName(p.id), where: this.#where(p.id) }));
  }

  /** Puts the card picked up back where it was. */
  #putBack() {
    const p = this.picked;
    if (!p) return;
    this.picked = null;
    this.list = p.before;
    this.say(t('putBack', { name: this.#cardName(p.id) }));
    void this.#focusCard(p.id, 'grip');
  }

  /* ─── Dragging: by the handle, or anywhere on the card with a mouse ─── */

  /** @param {PointerEvent} e */
  #down(e) {
    if (e.button !== 0 || this.saving) return;
    const target = /** @type {HTMLElement} */ (e.target);
    const card = /** @type {HTMLElement | null} */ (target.closest?.('.home-card[data-key]'));
    if (!card) return;
    const onGrip = !!target.closest('.home-grip');
    if (!onGrip && (e.pointerType !== 'mouse' || target.closest('cd-button, cd-menu, button, input'))) return;
    const id = /** @type {string} */ (card.dataset.key);
    const x0 = e.clientX, y0 = e.clientY;
    let dragging = false;
    /** @type {{ el: HTMLElement, s: number, c: number, before: boolean } | null} */
    let drop = null;
    const done = new AbortController();
    const mark = (/** @type {typeof drop} */ next) => {
      if (drop?.el !== next?.el || drop?.before !== next?.before) {
        drop?.el.removeAttribute('data-drop');
        next?.el.setAttribute('data-drop', next.c < 0 ? 'end' : next.before ? 'before' : 'after');
      }
      drop = next;
    };
    const stop = () => {
      done.abort();
      card.removeAttribute('data-dragging');
      card.style.removeProperty('translate');
      mark(null);
    };
    addEventListener('pointermove', (ev) => {
      if (ev.pointerId !== e.pointerId) return;
      const dx = ev.clientX - x0, dy = ev.clientY - y0;
      if (!dragging) {
        if (Math.hypot(dx, dy) < 6) return;
        dragging = true;
        card.setAttribute('data-dragging', '');
        if (this.picked) this.#drop();
      }
      ev.preventDefault();
      card.style.translate = `${dx}px ${dy}px`;
      mark(this.#dropAt(ev.clientX, ev.clientY, id));
    }, { signal: done.signal, passive: false });
    addEventListener('pointerup', (ev) => {
      if (ev.pointerId !== e.pointerId) return;
      const where = drop;
      stop();
      if (dragging && where) this.#dragTo(id, where);
    }, { signal: done.signal });
    addEventListener('pointercancel', stop, { signal: done.signal });
    this.ended.signal.addEventListener('abort', stop, { once: true, signal: done.signal });
    if (onGrip) e.preventDefault();
  }

  /**
   * Where a card dragged to `x`, `y` goes: before or after the card there, or
   * at the end of the section there (`c` -1).
   * @param {number} x @param {number} y @param {string} id
   */
  #dropAt(x, y, id) {
    const one = (/** @type {HTMLElement} */ el) => el.closest('.home-dash') && this.page.contains(el);
    for (const el of /** @type {HTMLElement[]} */ (document.elementsFromPoint(x, y))) {
      if (!one(el)) continue;
      const card = /** @type {HTMLElement | null} */ (el.closest('.home-card[data-key]'));
      if (card && card.dataset.key !== id) {
        const at = findCard(this.board, /** @type {string} */ (card.dataset.key));
        if (!at) return null;
        const r = card.getBoundingClientRect();
        const column = (this.page.querySelector('.home-dash')?.getAttribute('style') ?? '').includes('--tracks: 1;');
        const before = column ? y < r.top + r.height / 2 : x < r.left + r.width / 2;
        return { el: card, s: at.s, c: at.c, before };
      }
      const sec = /** @type {HTMLElement | null} */ (el.closest('.home-sec'));
      if (sec && !card) {
        const s = this.board.sections.findIndex((x) => x.id === sec.dataset.id);
        const slot = /** @type {HTMLElement | null} */ (sec.querySelector('.home-add-slot'));
        if (s >= 0 && slot) return { el: slot, s, c: -1, before: false };
      }
    }
    return null;
  }

  /** @param {string} id @param {{ s: number, c: number, before: boolean }} where */
  #dragTo(id, where) {
    const moved = this.change((b) => {
      const from = findCard(b, id);
      if (!from) return;
      let c = where.c < 0 ? b.sections[where.s].cards.length : where.c + (where.before ? 0 : 1);
      if (from.s === where.s && from.c < c) c--;
      moveCard(b, from, { s: where.s, c });
    });
    if (moved) this.say(t('dropped', { name: this.#cardName(id), where: this.#where(id) }));
  }

  /* ─── The card catalogue ─── */

  /** Opens the catalogue for section `i`. @param {number} i */
  openPicker(i) {
    this.picker = { open: true, section: i, query: '' };
    this.render();
  }

  /** The cards the catalogue offers, by group. */
  #catalogue() {
    const d = this.page.data;
    const has = (/** @type {string} */ r) => this.page.hardware.readings.has(r);
    const pumps = (d?.fanChannels() ?? []).filter((/** @type {any} */ c) => c.kind === 'pump' && c.has_rpm !== false);
    const devices = (Array.isArray(store.devices) ? store.devices : []).filter((x) => deviceLedCount(x) > 0);
    /** @type {{ group: string, list: Pick[], note?: string }[]} */
    return [
      { group: t('gNow'), list: [
        { type: 'alerts', name: this.page.cardName({ id: '', type: 'alerts', w: 2, h: 3 }), sub: t('cAlerts') },
      ] },
      { group: t('gSystem'), list: [
        { type: 'gauge', reading: 'cpu.temp', name: t('cCpuTemp'), sub: t('cCpuTempSub') },
        { type: 'stat', reading: 'cpu.load', name: t('cCpuLoad'), sub: t('cCpuLoadSub') },
        { type: 'gauge', reading: 'gpu.temp', name: t('cGpuTemp'), sub: t('cGpuTempSub') },
        { type: 'stat', reading: 'coolant', name: t('cCoolant'), sub: t('cCoolantSub') },
        { type: 'meter', reading: 'memory', name: t('cMemory'), sub: t('cMemorySub') },
        { type: 'stat', reading: 'whole-pc', name: t('cWholePc'), sub: t('cWholePcSub') },
      ] },
      { group: t('gCooling'), list: [
        { type: 'fans', name: t('cFans'), sub: t('cFansSub') },
        ...(pumps.length
          ? pumps.map((/** @type {any} */ p) => ({ type: /** @type {const} */ ('pump'), reading: `${p.device}/${p.channel}`, name: t('cPumpOf', { device: p.device_name || p.device }), sub: t('cPumpSub') }))
          : [{ type: /** @type {const} */ ('pump'), reading: '', name: t('cPump'), sub: t('cPumpSub') }]),
        { type: 'gpu-fans', name: t('cGpuFans'), sub: t('cGpuFansSub') },
        { type: 'curve', name: t('cCurve'), sub: t('cCurveSub') },
      ] },
      { group: t('gGpu'), list: [
        { type: 'power', reading: !has('gpu.power') && has('gpu.power_load') ? 'gpu.power_load' : 'gpu.power', name: t('cPower'), sub: t('cPowerSub') },
        { type: 'stat', reading: 'gpu.clock', name: t('cClock'), sub: t('cClockSub') },
        { type: 'pins', name: t('cPins'), sub: t('cPinsSub') },
        { type: 'gpu-preset', name: t('cPreset'), sub: t('cPresetSub') },
      ] },
      { group: t('gLighting'), note: devices.length ? '' : t('noDevices'), list: [
        { type: 'effect', name: t('cEffect'), sub: t('cEffectSub') },
        ...devices.map((x) => ({ type: /** @type {const} */ ('device'), reading: String(x.id), name: String(x.name || x.id), sub: t('cDeviceSub') })),
      ] },
    ];
  }

  /** The sensors the search finds: every `sensor:<id>` and Home's friendly readings. */
  #sensors() {
    const d = this.page.data;
    /** @type {{ name: string, label: string, hardware: string, kind: string }[]} */
    const all = [];
    for (const n of FRIENDLY) if (n !== 'coolant') all.push({ name: n, label: d?.info.get(n)?.label || n, hardware: '', kind: '' });
    for (const s of d?.sensors.values() ?? []) all.push({ name: s.name, label: s.label || s.name.replace(/^sensor:/, ''), hardware: s.hardware || '', kind: s.kind || '' });
    const words = this.picker.query.toLowerCase().split(/\s+/).filter(Boolean);
    return all.filter((s) => {
      const text = `${s.label} ${s.hardware} ${s.kind} ${s.name}`.toLowerCase();
      return words.every((w) => text.includes(w));
    });
  }

  /** Adds a card to the section the catalogue is for. @param {Pick} p */
  #add(p) {
    const b = this.board;
    const total = b.sections.reduce((n, s) => n + s.cards.length, 0);
    const si = Math.max(0, Math.min(this.picker.section, b.sections.length - 1));
    if (total >= LIMITS.cardsTotal || (b.sections[si]?.cards.length ?? 0) >= LIMITS.cards) {
      toast(t('tooMany', { n: LIMITS.cardsTotal, m: LIMITS.cards }), { kind: 'warn' });
      return;
    }
    let id = '';
    this.change((d) => {
      if (!d.sections.length) d.sections.push({ id: 'cards', title: '', span: 2, show: 'always', cards: [] });
      const [w, h] = SIZES[p.type][0];
      id = freeId((p.reading ? `${p.type}:${p.reading}` : p.type).slice(0, LIMITS.ref - 4), cardIds(d));
      d.sections[Math.max(0, Math.min(si, d.sections.length - 1))].cards.push({ id, type: p.type, w, h, ...(p.reading !== undefined ? { reading: p.reading } : {}) });
    });
    this.picker = { ...this.picker, open: false };
    this.say(t('added', { name: p.name }));
    void this.#focusCard(id, 'grip');
  }

  /** The catalogue's body. */
  #pickerBody() {
    const hw = this.page.hardware;
    const sec = this.board.sections[this.picker.section];
    const item = (/** @type {Pick} */ p) => {
      const has = available({ id: '', type: p.type, w: 1, h: 1, ...(p.reading !== undefined ? { reading: p.reading } : {}) }, hw);
      return html`<li><button type="button" class="home-pick" data-type=${p.type} data-reading=${p.reading ?? nothing} @click=${() => this.#add(p)}>
        <b>${p.name}</b><small>${p.sub}</small>${has ? nothing : html`<span class="home-pick-tag">${t('noDataHere')}</span>`}
      </button></li>`;
    };
    const found = this.#sensors();
    const shown = found.slice(0, 60);
    const d = this.page.data;
    return html`<div class="home-picker">
      ${sec ? html`<p class="home-faint">${t('pickerFor', { section: sec.title || t('sectionUntitled') })}</p>` : nothing}
      ${this.#catalogue().map((g) => html`<h3>${g.group}</h3>${g.note ? html`<p class="home-faint">${g.note}</p>` : nothing}<ul>${g.list.map(item)}</ul>`)}
      <h3>${t('gSensors')}</h3>
      <cd-input type="search" label=${t('findSensor')} placeholder=${t('findPlaceholder')} .value=${this.picker.query}
        @input=${(/** @type {Event} */ e) => { this.picker = { ...this.picker, query: String(/** @type {any} */ (e.currentTarget).value ?? '') }; this.render(); }}></cd-input>
      <ul class="home-pick-sensors">${shown.map((s) => {
        const v = d?.value(s.name);
        const unit = d?.sensors.get(s.name)?.unit || d?.info.get(s.name)?.unit || '';
        return item({ type: 'stat', reading: s.name, name: [s.label, s.hardware].filter(Boolean).join(' · '),
          sub: typeof v === 'number' ? `${formatNumber(Math.round(v * 10) / 10)} ${unit}`.trim() : s.name });
      })}</ul>
      ${!found.length ? html`<p class="home-faint">${t('noSensors')}</p>` : found.length > shown.length ? html`<p class="home-faint">${t('moreSensors', { n: found.length - shown.length })}</p>` : nothing}
    </div>`;
  }

  /** What edit mode adds after the dashboard: the catalogue. */
  extras() {
    return html`<cd-sheet class="home-sheet" heading=${t('pickerHeading')} ?open=${this.picker.open} .body=${() => this.#pickerBody()}
      @close=${() => {
        if (!this.picker.open) return;
        const i = this.picker.section;
        this.picker = { ...this.picker, open: false };
        this.render();
        void this.#focus(`.home-add-slot[data-section="${i}"]`);
      }}></cd-sheet>`;
  }
}

/** Puts `list` back where `from` was saved: a toast's Undo, of that change only. @param {Dashboard[]} list @param {Dashboard[]} from */
function restore(list, from) {
  const id = location.hash.match(/^#\/home\/([^/?]+)/)?.[1];
  saveBoards(list, from).then(() => {
    if (id && !list.some((d) => d.id === id)) location.hash = '#/home';
    toast(t('undone'), { kind: 'ok' });
  }, (e) => toast(t('notSaved', { why: e?.message || String(e) }), { kind: 'error' }));
}

/**
 * The "+ New" dialog: a name, and empty, the default cards or a copy of the
 * dashboard on show (the automatic Overview's copy is the default).
 * Resolves the dashboards with the new one, and its id; null when cancelled.
 * @param {Page} page
 * @returns {Promise<{ list: Dashboard[], id: string } | null>}
 */
export function newBoard(page) {
  const list = copy(page.boardList);
  const from = page.board;
  const names = new Set(list.map((d) => d.name));
  let n = list.length;
  while (names.has(t('newDefault', { n }))) n++;
  let name = t('newDefault', { n });
  let how = 'empty';
  /** @type {{ list: Dashboard[], id: string } | null} */
  let made = null;
  return new Promise((resolve) => {
    const create = () => {
      const clean = name.trim().slice(0, LIMITS.name);
      if (!clean) return;
      const id = freeId(slug(clean), new Set(list.map((d) => d.id)));
      const base = how === 'copy' ? editable(from, page) : how === 'default' ? editable(autoOverview(), page) : null;
      list.push({ id, name: clean, sections: base ? base.sections : [{ id: 'cards', title: '', span: 2, show: 'always', cards: [] }] });
      made = { list, id };
      dlg.close();
    };
    const dlg = openDialog({
      heading: t('newHeading'),
      body: () => html`<form class="home-new-form" @submit=${(/** @type {Event} */ e) => { e.preventDefault(); create(); }}>
        <cd-input label=${t('newName')} required autofocus maxlength=${LIMITS.name} .value=${name}
          @input=${(/** @type {Event} */ e) => { name = String(/** @type {any} */ (e.currentTarget).value ?? ''); }}></cd-input>
        <cd-segmented label=${t('newStart')} .value=${how} .options=${[{ value: 'empty', label: t('newEmpty') }, { value: 'default', label: t('newFromDefault') },
          ...(from.auto ? [] : [{ value: 'copy', label: t('newCopy', { name: from.name }) }])]}
          @change=${(/** @type {Event} */ e) => { how = String(/** @type {any} */ (e.currentTarget).value); }}></cd-segmented>
        <button type="submit" hidden></button>
      </form>`,
      footer: html`<cd-button label=${t('cancel')} @click=${() => dlg.close()}></cd-button>
        <cd-button primary label=${t('create')} @click=${create}></cd-button>`,
      onClose: () => resolve(made),
    });
  });
}
