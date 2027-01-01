// @ts-check
// Keybinds › Layouts (`#/keyboard/layouts`): Windows layouts of the user's own, each one
// of Windows' with keys in other places, or with accents that type at once. A gallery of
// ready-made ones for what is printed on the user's keyboard, each drawn and added with
// one click; the user's own with what Windows says about each; and the editor
// (layout-editor.js). The service puts them on the PC, for which Windows asks for
// permission (crates/candela-daemon/src/keyboard.rs; docs/develop/api/keyboards.md, "Keyboard layouts").
// With the Keyboard layouts module, for the PC Candela runs on, on Windows.

import { api, reportError, storage, store, toast } from '../../core.js';
import { CdElement } from '../../base/element.js';
import { html, nothing, repeat } from '../../base/lit.js';
import '../../kit/button.js';
import '../../kit/card.js';
import '../../kit/display.js';
import '../../kit/keyboard.js';
import '../../kit/layout.js';
import '../../kit/list.js';
import '../../kit/select.js';
import { altgrLetters, likelyPrinted, likelyShape, readyMade } from '../../lib/keyboard.js';
import { formatList, messages } from '../../lib/i18n.js';
import { moduleName } from '../../lib/module-words.js';
import { enc, isObj } from '../../lib/util.js';
import { loadArea } from '../../language.js';
import { onThisPc } from '../../shell.js';
import { poll } from '../../ui.js';
import { editLayout } from './layout-editor.js';
import { TIMEOUT, addedText, asDraft, asksText, free, lettersName, nameOf, readyName, trouble } from './layout-words.js';

/** @typedef {import('./layout-words.js').View} View @typedef {import('./layout-words.js').Layout} Layout */
/** @typedef {import('./layout-words.js').Draft} Draft @typedef {import('./layout-words.js').Drawn} Drawn */
/** @typedef {import('../../lib/keyboard.js').Ready} Ready */

const t = messages('keyboard.layouts', {
  loading: 'Loading…',
  older: 'Keyboard layouts need a newer version of the Candela service.',
  otherPc: 'Keyboard layouts can be made and changed on the PC Candela runs on.',
  notWindows: 'Keyboard layouts are for Windows.',
  off: 'Layouts with the keys where you want them',
  offText: 'The {module} module makes Windows layouts of your own: the US layout for programming on a German keyboard, say, with Y and Z where they are printed.',
  turnOn: 'Turn on',
  turningOn: 'Turning on…',
  aboutIt: 'About the module',
  couldnt: 'Couldn’t read the keyboard layouts.',
  busy: 'A layout is being changed. If Windows asks for permission, its window may be behind this one.',
  // The ready-made ones.
  ready: 'Ready-made',
  readyText: 'Real Windows layouts for your keyboard. Add one, and Win+Space changes to it.',
  printed: 'Printed on your keyboard',
  groupMine: 'In your list',
  groupAll: 'All of Windows’ layouts',
  forUs: 'US signs for programming, with the letters where your keyboard has them.',
  forAccents: 'US signs for programming, and AltGr types {letters}. Quotes type at once.',
  forOwn: 'Types like {base}, with the letters where your keyboard has them.',
  forAtOnce: '{signs} type at once instead of waiting for the next letter, as programming needs.',
  forGerman: 'German signs and umlauts, with the letters where your keyboard has them.',
  forOrder: 'The signs of your keyboard, with the letters in {letters}’s order: the most used ones under the fingers.',
  add: 'Add',
  adding: 'Adding…',
  addNamed: 'Add {name}',
  change: 'Change it first',
  changeNamed: 'Change {name} before adding it',
  have: 'In your layouts',
  // The user's own.
  mine: 'Your layouts',
  mineText: 'They work in every program, also while Candela isn’t running.',
  create: 'New layout',
  none: 'None yet',
  noneText: 'Add a ready-made one, or make your own from any layout Windows has.',
  moved: '{keys} moved',
  movedMany: { one: '{n} key moved', other: '{n} keys moved' },
  lettersOf: 'letters as on {letters}',
  atOnce: 'accents type at once',
  stateOn: 'On',
  stateOff: 'Not in your list',
  stateMissing: 'Not on this PC',
  stateChanged: 'Change not applied',
  notKnown: 'This PC has it, but your settings don’t: another account made it, or your settings were started anew since.',
  putInList: 'Put in my list',
  putOnPc: 'Put on this PC',
  applyChange: 'Apply the change',
  doing: 'One moment…',
});

/** The module's id (`optional_modules`, `#/modules/<id>`). */
const MODULE = 'keyboard_layouts';
/** Up to this many keys are named one by one. */
const NAMED = 6;

/** A ready-made layout as the drawings are kept by. @param {{ base: string, letters: string | null, accents_at_once: boolean }} r */
const idOf = (r) => `${r.base}/${r.letters ?? ''}/${r.accents_at_once}`;

class CdKeyboardLayouts extends CdElement {
  static boxless = true;

  static properties = {
    view: { state: true },
    error: { state: true },
    adding: { state: true },
    printed: { state: true },
    turningOn: { state: true },
    off: { state: true },
  };

  /** What the ready-made layouts type, by idOf(); null while asked, or when there is no answer. @type {Map<string, Drawn | null>} */
  #drawn = new Map();

  constructor() {
    super();
    /** @type {View | null} */
    this.view = null;
    /** @type {any} */
    this.error = null;
    /** The layout being put on with a button here: a ready-made one's idOf(), or a layout's id. */
    this.adding = '';
    /** The layout printed on the keyboard, once the user said so. */
    this.printed = String(storage.get('keyboard.printed') || '');
    this.turningOn = false;
    /** The module is off. */
    this.off = false;
    /** The module names' words were asked for, while the module is off. */
    this.namesAsked = false;
  }

  connectedCallback() {
    super.connectedCallback();
    const life = this.life;
    this.#load();
    // The user may have changed the list in Windows' settings meanwhile.
    window.addEventListener('focus', () => this.#load(), { signal: life });
    // While a change runs (one started before the page was opened, too).
    poll(async () => { if (this.view?.busy && !this.adding) await this.#load(); }, 2000, life);
  }

  /** @param {boolean} [ask]  Also when the last status said the module is off. */
  async #load(ask = false) {
    if (!onThisPc()) return;
    const life = this.life;
    const on = store.status?.optional_modules;
    if (!ask && !this.view && Array.isArray(on) && !on.includes(MODULE)) {
      this.off = true;
      return;
    }
    try {
      const view = await api.get('/api/keyboard');
      if (life.aborted) return;
      this.error = null;
      this.off = false;
      this.#show(isObj(view) ? /** @type {View} */ (/** @type {unknown} */ (view)) : null);
    } catch (e) {
      if (life.aborted || this.view) return;
      this.off = /** @type {any} */ (e)?.status === 404 && !/** @type {any} */ (e).missing;
      this.error = this.off ? null : e;
    }
  }

  /** @param {View | null} view */
  #show(view) {
    this.view = view;
    if (view?.available && !view.error) this.#draw(view);
  }

  /** The layout on the user's keyboard, as they said or as it most likely is. @param {View} view */
  #printedOn(view) {
    return view.windows.some((w) => w.id === this.printed && w.usable) ? this.printed : likelyPrinted(view);
  }

  /** Asks what the ready-made layouts type, each once. @param {View} view */
  async #draw(view) {
    const printed = this.#printedOn(view);
    const all = [{ base: printed, letters: null, accents_at_once: false }, ...readyMade(view, printed)];
    const asked = all.filter((r) => !this.#drawn.has(idOf(r)));
    for (const r of asked) this.#drawn.set(idOf(r), null);
    await Promise.all(asked.map(async (r) => {
      try {
        this.#drawn.set(idOf(r), await api.post('/api/keyboard/preview', { base: r.base, letters: r.letters, accents_at_once: r.accents_at_once }));
      } catch { /* It isn't offered then. */ }
    }));
    if (asked.length) this.requestUpdate();
  }

  /**
   * Sends a layout to the service and says how it ended.
   * @param {string} key  What `adding` names meanwhile. @param {string | null} id  null: a new one. @param {Draft} draft
   */
  async #put(key, id, draft) {
    this.adding = key;
    try {
      const view = await (id ? api.put(`/api/keyboard/layouts/${enc(id)}`, draft, { timeout: TIMEOUT }) : api.post('/api/keyboard/layouts', draft, { timeout: TIMEOUT }));
      this.#show(view);
      const why = trouble(view.result);
      if (why) toast(why, { kind: 'warn', timeout: 9000 });
      else toast(addedText(draft.name), { kind: 'ok', timeout: 6000 });
    } catch (e) {
      reportError(e);
      await this.#load();
    } finally {
      this.adding = '';
    }
  }

  async #turnOn() {
    this.turningOn = true;
    try {
      await api.put(`/api/modules/${MODULE}`, { installed: true });
      await this.#load(true);
    } catch (e) {
      reportError(e);
    } finally {
      this.turningOn = false;
    }
  }

  /** @param {Layout | null} layout @param {Partial<Draft>} [start] */
  #edit(layout, start) {
    if (this.view) editLayout(this.view, layout, start, (view) => this.#show(view));
  }

  /** The keys of a layout that moved, in the alphabet's order: "Y and Z moved", or how many. @param {string[]} moved */
  #moved(moved) {
    if (!moved.length) return '';
    if (moved.length > NAMED) return t('movedMany', { n: moved.length });
    return t('moved', { keys: formatList([...moved].sort((a, b) => a.localeCompare(b))) });
  }

  /** What a ready-made layout is for. @param {View} view @param {Ready} r @param {Drawn} drawn */
  #what(view, r, drawn) {
    switch (r.kind) {
      case 'us': return t('forUs');
      case 'accents': {
        const own = this.#drawn.get(idOf({ base: this.#printedOn(view), letters: null, accents_at_once: false }));
        return t('forAccents', { letters: formatList(altgrLetters(drawn.keys, own?.keys ?? [])) });
      }
      case 'german': return t('forGerman');
      case 'atOnce': {
        const typed = drawn.keys.filter((k) => k.changed).flatMap((k) => [k.plain, k.shift, k.altgr, k.shift_altgr]);
        const accents = new Set(this.#drawn.get(idOf({ ...r, accents_at_once: false }))?.keys
          .flatMap((k) => [k.plain, k.shift, k.altgr, k.shift_altgr]).flatMap((x) => (x?.accent ? [x.text] : [])));
        return t('forAtOnce', { signs: formatList([...new Set(typed.flatMap((x) => (x && accents.has(x.text) ? [x.text] : [])))]) });
      }
      case 'colemak':
      case 'dvorak': return t('forOrder', { letters: lettersName(view, r.letters ?? '') });
      default: return t('forOwn', { base: nameOf(view, r.base) });
    }
  }

  /** @param {View} view @param {string} printed @param {Ready} r */
  #card(view, printed, r) {
    const drawn = this.#drawn.get(idOf(r));
    if (!drawn?.keys.some((k) => k.changed)) return nothing;
    const name = readyName(view, r, drawn);
    const key = idOf(r);
    const have = view.layouts.some((l) => idOf(l) === key && !l.swaps.length);
    /** @returns {Draft} */
    const draft = () => ({ name: free(view, name), base: r.base, letters: r.letters, swaps: [], accents_at_once: r.accents_at_once, language: null, instead: false });
    return html`<cd-card level="3" heading=${name} help=${this.#what(view, r, drawn)}>
      <cd-keyboard picture shape=${likelyShape(printed)} label=${this.#moved(drawn.moved) || name} .keys=${drawn.keys}></cd-keyboard>
      <cd-toolbar>${have ? html`<cd-badge tone="ok">${t('have')}</cd-badge>` : html`<cd-button small label=${t('add')} full-label=${t('addNamed', { name })} busy-label=${t('adding')}
          ?busy=${this.adding === key} ?disabled=${(!!this.adding && this.adding !== key) || (view.busy && !this.adding)} @click=${() => this.#put(key, null, draft())}></cd-button>
        <cd-button small ghost label=${t('change')} full-label=${t('changeNamed', { name })} ?disabled=${!!this.adding || view.busy}
          @click=${() => this.#edit(null, draft())}></cd-button>`}</cd-toolbar>
    </cd-card>`;
  }

  /** @param {View} view */
  #ready(view) {
    const printed = this.#printedOn(view);
    const option = (/** @type {View['windows'][number]} */ w) => ({ value: w.id, label: w.name, group: w.mine ? t('groupMine') : t('groupAll') });
    const usable = view.windows.filter((w) => w.usable);
    const all = readyMade(view, printed);
    return html`<cd-section heading=${t('ready')} help=${t('readyText')}>
      <cd-toolbar text=${t('printed')}><cd-select hide-label label=${t('printed')} settle="-1" .value=${printed} ?disabled=${!!this.adding}
        .options=${[...usable.filter((w) => w.mine), ...usable.filter((w) => !w.mine)].map(option)}
        @change=${(/** @type {Event} */ e) => {
          this.printed = /** @type {any} */ (e.currentTarget).value;
          storage.set('keyboard.printed', this.printed);
          this.#draw(view);
        }}></cd-select></cd-toolbar>
      ${all.some((r) => this.#drawn.get(idOf(r))) ? html`<cd-grid min="280px">${repeat(all, (r) => idOf(r), (r) => this.#card(view, printed, r))}</cd-grid>`
        : html`<cd-toolbar text=${t('loading')}></cd-toolbar>`}
    </cd-section>`;
  }

  /** @param {View} view @param {Layout} l */
  #row(view, l) {
    const [badge, tone] = {
      on: [t('stateOn'), 'ok'], off: [t('stateOff'), ''], missing: [t('stateMissing'), 'warn'], changed: [t('stateChanged'), 'warn'],
    }[l.state] ?? [l.state, ''];
    const todo = { off: t('putInList'), missing: t('putOnPc'), changed: t('applyChange'), on: '' }[l.state];
    const from = [nameOf(view, l.base), l.letters && t('lettersOf', { letters: lettersName(view, l.letters) }), this.#moved(l.moved), l.accents_at_once && t('atOnce')];
    return html`<cd-item icon="k-keyboard" heading=${l.name} description=${from.filter(Boolean).join(' · ')} status=${l.known ? '' : t('notKnown')}
      .end=${html`<cd-badge tone=${tone}>${badge}</cd-badge>`} open @open=${() => this.#edit(l)}
      .after=${todo ? html`<cd-button small label=${todo} full-label=${`${todo}: ${l.name}`} busy-label=${t('doing')} ?busy=${this.adding === l.id}
        ?disabled=${(!!this.adding && this.adding !== l.id) || (view.busy && !this.adding)} @click=${() => this.#put(l.id, l.id, asDraft(l))}></cd-button>` : null}></cd-item>`;
  }

  /** @param {View} view */
  #mine(view) {
    return html`<cd-section heading=${t('mine')} help=${t('mineText')}
      .actions=${html`<cd-button icon="plus" label=${t('create')} ?disabled=${!!this.adding || view.busy} @click=${() => this.#edit(null)}></cd-button>`}>
      ${view.layouts.length ? html`<cd-list label=${t('mine')}>${repeat(view.layouts, (l) => l.id, (l) => this.#row(view, l))}</cd-list>`
        : html`<cd-empty heading=${t('none')} text=${t('noneText')}></cd-empty>`}
    </cd-section>`;
  }

  render() {
    const [e, view] = [this.error, this.view];
    if (!onThisPc()) return html`<cd-note text=${t('otherPc')}></cd-note>`;
    if (e?.missing) return html`<cd-note text=${t('older')}></cd-note>`;
    if (this.off) {
      // The module's name as the module list says it: its words come once, when needed.
      if (!this.namesAsked) {
        this.namesAsked = true;
        loadArea('catalogue').then(() => this.requestUpdate(), () => {});
      }
      return html`<cd-empty heading=${t('off')} text=${t('offText', { module: moduleName('Keyboard layouts') })}
        .actions=${html`<cd-button primary label=${t('turnOn')} busy-label=${t('turningOn')} ?busy=${this.turningOn} @click=${() => this.#turnOn()}></cd-button>
          <cd-button ghost label=${t('aboutIt')} href=${`#/modules/${MODULE}`}></cd-button>`}></cd-empty>`;
    }
    if (e || view?.error) return html`<cd-note tone="bad" heading=${t('couldnt')} text=${e?.message ?? view?.error}></cd-note>`;
    if (!view) return html`<cd-toolbar text=${t('loading')}></cd-toolbar>`;
    if (!view.available) return html`<cd-note text=${t('notWindows')}></cd-note>`;
    // The user's own first, once there are any.
    return html`${this.adding ? html`<cd-note live text=${asksText()}></cd-note>` : view.busy ? html`<cd-note live text=${t('busy')}></cd-note>` : nothing}
      ${view.layouts.length ? [this.#mine(view), this.#ready(view)] : [this.#ready(view), this.#mine(view)]}`;
  }
}
customElements.define('cd-keyboard-layouts', CdKeyboardLayouts);
