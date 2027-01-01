// @ts-check
// Keybinds › Keys (`#/keyboard/keys`): what the keys of a keyboard do that keeps that
// itself, as Keychron's do. The keyboard is drawn on one of its layers; a click on a key
// (or on the knob) gives it something else to do (stored-dialog.js), has it change places
// with another, makes it one of Candela's hotkeys, or puts it back. Under it the list of what is changed. Everything is
// stored in the keyboard and works on every computer; the service keeps a copy of how it
// was (crates/candela-daemon/src/keyboards/stored.rs; docs/develop/api/keyboards.md, "Keyboards").

import { LONG_TIMEOUT, api, reportError, storage, toast } from '../../core.js';
import { CdElement } from '../../base/element.js';
import { html, nothing, repeat } from '../../base/lit.js';
import '../../kit/button.js';
import { confirmDialog } from '../../kit/dialog.js';
import '../../kit/display.js';
import '../../kit/keymap.js';
import '../../kit/layout.js';
import '../../kit/list.js';
import '../../kit/segmented.js';
import '../../kit/select.js';
import { actionIcon, actionText } from '../../lib/actions.js';
import { sameHotkey } from '../../lib/hotkey.js';
import { formatDate, language, messages } from '../../lib/i18n.js';
import {
  baseLayer, cellOf, doing, drawnLayer, forOtherSystem, keyName, layerName, layerOrder, numberAt, plainNumber, sameSpot, spareAt, sparesSent, spotName, spotsOf, swapped, undone,
} from '../../lib/stored.js';
import { enc } from '../../lib/util.js';
import { onThisPc } from '../../shell.js';
import { onDevices } from './board-pick.js';
import { allHotkeys, hotkeyOnKey } from './hotkey-dialog.js';
import { askFirst, editKey, spotTitle } from './stored-dialog.js';

/** @typedef {import('../../lib/stored.js').Stored} Stored @typedef {import('../../lib/stored.js').Spot} Spot @typedef {import('../../lib/stored.js').Change} Change */
/** @typedef {{ id: string, name: string, connected?: boolean, keeps_keys?: boolean }} Keyboard */

const t = messages('keyboard.stored', {
  loading: 'Reading the keyboard…',
  older: 'The keys of a keyboard need a newer version of the Candela service.',
  couldnt: 'Couldn’t read the keyboard’s keys.',
  tryAgain: 'Try again',
  otherPc: 'Keys can be changed on the PC Candela runs on.',
  // No such keyboard.
  none: 'No keyboard here that keeps its keys itself',
  noneText: 'Keychron and Lemokey keyboards do: Candela can change what their keys and knob do, and that then works on every computer. Connect one with its cable, turn on its module and the experimental drivers.',
  modules: 'Open Modules',
  layouts: 'Move keys in Windows instead',
  // Unplugged, or off.
  away: '{name} isn’t connected now',
  awayText: 'Once it is back, Candela reads its keys again by itself.',
  // The drawing.
  keyboard: 'Keyboard',
  layer: 'Layer',
  text: 'Click a key to change what it does. The keyboard keeps it, so it works on every computer. Marked keys are changed.',
  textLook: 'The keyboard itself keeps what each key does, so it works on every computer. Marked keys are changed.',
  readAgain: 'Read again',
  otherSystem: 'The keyboard is set to “{layer}” now. What you change here counts once its switch is at the other system.',
  pressed: 'Pressed',
  turnedLeft: 'Turned left',
  turnedRight: 'Turned right',
  what: '{how}: {what}',
  change: 'Change…',
  swap: 'Swap with another key…',
  asHotkey: 'Use as a hotkey…',
  changeHotkey: 'Change the hotkey…',
  hotkey: '{key}: {does}',
  putBack: 'Put back: {what}',
  before: '{what} (before: {first})',
  swapping: 'Now click the key that changes places with {key}.',
  cancel: 'Cancel',
  sameAlready: 'Both keys do the same.',
  // Changed elsewhere.
  elsewhere: { one: 'One key doesn’t do what Candela left it to do', other: '{n} keys don’t do what Candela left them to do' },
  elsewhereText: 'A firmware update or a reset puts all keys back, and other programs can change them too.',
  putLast: 'Set them up again',
  keep: 'Keep it this way',
  // The list.
  changed: 'Changed keys',
  nothingYet: 'Every key does what it always did',
  nothingText: 'Click a key above, or start with one of these:',
  swapYz: 'Swap Y and Z',
  capsTo: 'Caps Lock becomes {key}',
  since: 'Candela keeps a copy of how the keys were on {date}.',
  now: '{key} is now {what}',
  wasOn: 'On “{layer}”, before: {first}',
  back: 'Put back',
  backNamed: 'Put {key} back',
  backAll: 'Put all back…',
  backAllAsk: 'Put every key back?',
  backAllText: 'All keys on all layers do again what they did on {date}, before Candela’s first change.',
  backAllDo: 'Put all back',
  // What came of it.
  stored: 'Stored in the keyboard',
  restored: 'The keys are as they were',
  kept: 'Candela leaves the keys as they are now',
  undo: 'Undo',
  failedChanged: 'Another program changed this key meanwhile. Nothing more was stored; look at it again.',
  failedNotTaken: 'The keyboard didn’t store it: it still does what it did before.',
  close: 'Close VIA or Keychron Launcher while you change keys here: two programs that ask the keyboard at once confuse each other. Macros, and what a magnetic key does by depth, are still set there.',
});

/** What Caps Lock is given most often. @type {[string, string][]} */
const FOR_CAPS = [['Escape', 'Esc'], ['ControlLeft', 'Ctrl']];

class CdKeyboardStored extends CdElement {
  static boxless = true;

  static properties = {
    keyboards: { state: true },
    shown: { state: true },
    view: { state: true },
    layer: { state: true },
    error: { state: true },
    working: { state: true },
    swapping: { state: true },
    hotkeys: { state: true },
  };

  constructor() {
    super();
    /** Those that keep their keys; null until asked. @type {Keyboard[] | null} */
    this.keyboards = null;
    /** The id of the one that shows. */
    this.shown = '';
    /** @type {import('../../lib/board.js').Keys} */
    this.keys = {};
    /** @type {Stored | null} */
    this.view = null;
    /** The layer that shows; -1 for the one in use. */
    this.layer = -1;
    /** @type {any} */
    this.error = null;
    this.working = false;
    /** The key that changes places with the next one clicked. */
    this.swapping = '';
    /** Candela's hotkeys; null where there can be none. @type {import('./hotkey-dialog.js').Hotkey[] | null} */
    this.hotkeys = null;
  }

  connectedCallback() {
    super.connectedCallback();
    this.#open();
    this.#loadHotkeys();
    window.addEventListener('focus', () => this.#loadHotkeys(), { signal: this.life });
    // The keyboard layout may have changed meanwhile.
    window.addEventListener('focus', () => this.#look(), { signal: this.life });
    onDevices(() => this.#look(), this.life);
    window.addEventListener('keydown', (e) => { if (e.key === 'Escape') this.swapping = ''; }, { signal: this.life });
  }

  /** The keyboard that shows. */
  get #keyboard() {
    return this.keyboards?.find((k) => k.id === this.shown);
  }

  /** Whether it is unplugged, or off. */
  get #away() {
    return this.#keyboard?.connected === false;
  }

  /** Whether nothing can be changed now. */
  get #still() {
    return this.working || this.#away;
  }

  get #path() {
    return `/api/keyboards/${enc(this.shown)}/keys`;
  }

  /**
   * The one to show of those there are: what shows already stays, as a change is about its
   * keys; else the one chosen last, before it one that is connected.
   * @param {Keyboard[]} all
   */
  #choice(all) {
    const chosen = all.find((k) => k.id === storage.get('keyboard.stored'));
    const here = chosen && chosen.connected !== false ? chosen : all.find((k) => k.connected !== false);
    return (all.find((k) => k.id === this.shown) ?? here ?? chosen ?? all[0])?.id ?? '';
  }

  /** Which keyboards there are, and what their keys type; reads one that wasn't there. */
  async #look() {
    const life = this.life;
    try {
      const found = await api.get('/api/keyboards');
      if (life.aborted) return;
      const [was, away] = [this.shown, this.#away];
      this.keys = found.keys ?? {};
      this.keyboards = (found.keyboards ?? []).filter((/** @type {Keyboard} */ k) => k.keeps_keys);
      this.shown = this.#choice(this.keyboards);
      if (this.#away) this.swapping = '';
      if (this.shown !== was) await this.#read();
      else if (away && !this.#away) await this.#read(!!this.view);
      else this.requestUpdate();
    } catch (e) {
      if (!life.aborted && !this.keyboards) this.error = e;
    }
  }

  async #open() {
    this.error = null;
    await this.#look();
  }

  /** Asks the keyboard for its keys. @param {boolean} [again]  What shows stays until it answers. */
  async #read(again = false) {
    const life = this.life;
    const id = this.shown;
    this.error = null;
    this.swapping = '';
    if (!again) {
      this.view = null;
      this.layer = -1;
    }
    if (!id || this.#away) return;
    this.working = again;
    try {
      const view = await api.get(this.#path, { timeout: LONG_TIMEOUT });
      if (!life.aborted && this.shown === id) this.view = view;
    } catch (e) {
      if (!life.aborted && this.shown === id) this.error = e;
    } finally {
      this.working = false;
    }
  }

  get #layer() {
    return this.layer >= 0 || !this.view ? this.layer : baseLayer(this.view);
  }

  /* ─── Changes ─── */

  /** What went wrong halfway, in words; '' when nothing did. @param {Stored} view */
  #failed(view) {
    const error = view.result?.error;
    if (!error) return '';
    return { changed: t('failedChanged'), not_taken: t('failedNotTaken') }[error.code] ?? error.text;
  }

  /**
   * Stores changes in the keyboard and offers to undo them. Throws what the service says.
   * @param {Change[]} changes @param {boolean} sure
   */
  async #store(changes, sure) {
    const before = /** @type {Stored} */ (this.view);
    const view = await api.patch(this.#path, { changes, sure }, { timeout: LONG_TIMEOUT });
    this.view = view;
    const failed = this.#failed(view);
    if (failed) throw new Error(failed);
    const back = undone(before, view, changes.map((c) => c.at));
    toast(t('stored'), { kind: 'ok', ...(back.length ? { action: { label: t('undo'), run: () => this.#change(back) } } : {}) });
  }

  /** A change made on the page itself: asks in a dialog, and errors are a message. @param {Change[]} changes */
  async #change(changes) {
    if (this.working || !changes.length) return;
    this.working = true;
    try {
      await askFirst(/** @type {Stored} */ (this.view), (sure) => this.#store(changes, sure));
    } catch (e) {
      reportError(e);
    } finally {
      this.working = false;
    }
  }

  async #loadHotkeys() {
    const life = this.life;
    const hotkeys = await allHotkeys();
    if (!life.aborted) this.hotkeys = hotkeys;
  }

  /** The hotkey of a spot that sends a spare key. @param {Stored} view @param {Spot} at */
  #hotkeyAt(view, at) {
    const key = spareAt(view, at);
    return key ? this.hotkeys?.find((h) => sameHotkey(h.key, key)) : undefined;
  }

  /** Makes a key one of Candela's hotkeys, or changes the one it is. @param {Stored} view @param {Spot} at */
  #useAsHotkey(view, at) {
    hotkeyOnKey({
      heading: spotTitle(view, at, this.keys), key: spareAt(view, at), used: sparesSent(view),
      store: async (key) => {
        const now = /** @type {Stored} */ (this.view);
        // Stored already, and only the hotkey failed.
        if (spareAt(now, at) === key) return true;
        const parts = key.split('+');
        const [code, held] = [/** @type {string} */ (parts.at(-1)), parts.slice(0, -1)];
        const change = { at, was: numberAt(now, at), to: /** @type {number} */ (plainNumber(now, code)), ...(held.length ? { with: held } : {}) };
        return askFirst(now, (sure) => this.#store([change], sure));
      },
      onView: (hotkeys) => { this.hotkeys = hotkeys; },
    });
  }

  /** Puts a copy back, or takes the keys as they are. @param {'first' | 'last' | 'keep'} to */
  async #restore(to) {
    this.working = true;
    try {
      const view = to === 'keep' ? await api.post(`${this.#path}/keep`, {}, { timeout: LONG_TIMEOUT }) : await api.post(`${this.#path}/restore`, { to }, { timeout: LONG_TIMEOUT });
      this.view = view;
      const failed = this.#failed(view);
      if (failed) throw new Error(failed);
      toast(to === 'keep' ? t('kept') : to === 'first' ? t('restored') : t('stored'), { kind: 'ok' });
    } catch (e) {
      reportError(e);
    } finally {
      this.working = false;
    }
  }

  async #backAll() {
    const date = this.#since();
    if (await confirmDialog({ heading: t('backAllAsk'), message: t('backAllText', { date }), confirm: t('backAllDo'), danger: false })) this.#restore('first');
  }

  /** When the first copy was taken. */
  #since() {
    return formatDate(new Date((this.view?.copy?.at ?? 0) * 1000), { dateStyle: 'medium' });
  }

  /** @param {string} id  A key of the drawing. */
  #picked(id) {
    const view = /** @type {Stored} */ (this.view);
    const from = this.swapping;
    this.swapping = '';
    if (!from || from === id || !view.map[id]) return;
    const changes = swapped(view, this.#layer, from, id);
    if (changes.length) this.#change(changes);
    else toast(t('sameAlready'));
  }

  /* ─── The drawing ─── */

  /** How a spot is used: "Turned left"; '' for a key. @param {Stored} view @param {Spot} at */
  #how(view, at) {
    if ('turn' in at) return at.turn === 'left' ? t('turnedLeft') : t('turnedRight');
    return view.board.knobs.some((k) => k.cell === at.cell) ? t('pressed') : '';
  }

  /** What each key does, and what can be done with it. @param {Stored} view */
  #marks(view) {
    const layer = this.#layer;
    const words = (/** @type {number} */ n, /** @type {Spot} */ at) => doing(view, n, at, this.keys).text;
    /** @type {Record<string, import('../../kit/keymap.js').Mark>} */
    const marks = {};
    const spare = !!this.hotkeys && plainNumber(view, 'F13') !== null;
    for (const key of drawnLayer(view, layer, this.keys).keys) {
      const spots = spotsOf(view, key.id, layer).map((at) => {
        const hotkey = this.#hotkeyAt(view, at);
        const how = this.#how(view, at);
        const sends = words(numberAt(view, at), at);
        const now = hotkey ? t('hotkey', { key: sends, does: actionText(hotkey.do, hotkey.what, hotkey.name) }) : sends;
        const was = view.changed.find((c) => sameSpot(c.at, at));
        const what = how ? t('what', { how, what: now }) : now;
        return { at, was, what, hotkey, text: was ? t('before', { what, first: words(was.first, at) }) : what };
      });
      const items = spots.flatMap(({ at, was, what, hotkey }) => [
        { group: what },
        { label: t('change'), icon: 'edit', run: () => editKey({ view, at, keys: this.keys, store: (changes, sure) => this.#store(changes, sure) }) },
        ...(spare ? [{ label: t(hotkey ? 'changeHotkey' : 'asHotkey'), icon: 'k-keyboard', run: () => this.#useAsHotkey(view, at) }] : []),
        ...('cell' in at && !key.round ? [{ label: t('swap'), icon: 'mirror', run: () => { this.swapping = at.cell; } }] : []),
        ...(was ? [{ label: t('putBack', { what: words(was.first, at) }), icon: 'undo', run: () => this.#change([{ at, was: numberAt(view, at), to: was.first }]) }] : []),
      ]);
      // An icon only where a hotkey is: a changed key alone has none.
      const hotkey = spots.find((s) => s.hotkey)?.hotkey;
      marks[key.id] = {
        text: spots.map((s) => s.text).join('\n'),
        icon: hotkey ? actionIcon(hotkey.do.action) : '',
        tone: spots.some((s) => s.was) ? 'changed' : key.faint ? 'faint' : 'plain',
        items: onThisPc() && !this.swapping ? items : undefined,
      };
    }
    return marks;
  }

  /** Which keyboard shows, where there are several. */
  #picker() {
    const all = this.keyboards ?? [];
    if (all.length < 2) return nothing;
    const pick = (/** @type {Event} */ e) => {
      this.shown = /** @type {any} */ (e.currentTarget).value;
      storage.set('keyboard.stored', this.shown);
      this.#read();
    };
    return html`<cd-select small hide-label label=${t('keyboard')} .value=${this.shown} .options=${all.map((k) => ({ value: k.id, label: k.name }))} @change=${pick}></cd-select>`;
  }

  /** @param {Stored} view */
  #drawing(view) {
    const layer = this.#layer;
    const order = layerOrder(view);
    const set = (/** @type {Event} */ e) => { this.layer = Number(/** @type {any} */ (e.currentTarget).value); this.swapping = ''; };
    const options = order.map((l) => ({ value: String(l), label: layerName(view, l) }));
    // A knob that can't be pressed has nothing to change places with.
    const pickable = this.swapping ? (/** @type {{ id: string }} */ k) => !!view.map[k.id] : null;
    const name = this.#keyboard?.name ?? view.name;
    return html`<cd-section heading=${name} help=${onThisPc() ? `${t('text')} ${t('close')}` : t('textLook')} .actions=${html`<cd-button ghost small icon="refresh" label=${t('readAgain')}
        ?disabled=${this.#still} @click=${() => this.#read(true)}></cd-button>`}>
      <cd-toolbar>
        ${this.#picker()}
        ${options.length > 4 ? html`<cd-select small hide-label label=${t('layer')} .options=${options} .value=${String(layer)} @change=${set}></cd-select>`
          : html`<cd-segmented small hide-label label=${t('layer')} .options=${options} .value=${String(layer)} @change=${set}></cd-segmented>`}
      </cd-toolbar>
      ${forOtherSystem(view, layer) ? html`<cd-note text=${t('otherSystem', { layer: layerName(view, baseLayer(view)) })}></cd-note>` : nothing}
      ${this.swapping ? html`<cd-note live text=${t('swapping', { key: keyName(view, this.swapping, this.keys) })}><cd-button small label=${t('cancel')}
        @click=${() => { this.swapping = ''; }}></cd-button></cd-note>` : nothing}
      <cd-keymap label=${name} .board=${drawnLayer(view, layer, this.keys)} .marks=${this.#marks(view)} .pickable=${pickable} picked=${this.swapping}
        ?disabled=${this.#still || !onThisPc()} lang=${language()} @key=${(/** @type {CustomEvent} */ e) => this.#picked(e.detail.id)}></cd-keymap>
    </cd-section>`;
  }

  /* ─── What is changed ─── */

  /** Ways to start: Y and Z, and what people give Caps Lock. @param {Stored} view */
  #starters(view) {
    const layer = this.#layer;
    const [y, z, caps] = ['KeyY', 'KeyZ', 'CapsLock'].map((code) => cellOf(view, layer, code));
    const swap = y && z ? swapped(view, layer, y, z) : [];
    const was = plainNumber(view, 'CapsLock');
    return [
      ...(swap.length ? [html`<cd-button icon="mirror" label=${t('swapYz')} ?disabled=${this.#still} @click=${() => this.#change(swap)}></cd-button>`] : []),
      ...(caps && was !== null ? FOR_CAPS.flatMap(([code, key]) => {
        const to = plainNumber(view, code);
        return to === null ? [] : [html`<cd-button label=${t('capsTo', { key })} ?disabled=${this.#still}
          @click=${() => this.#change([{ at: { layer, cell: caps }, was, to }])}></cd-button>`];
      }) : []),
    ];
  }

  /** @param {Stored} view */
  #changed(view) {
    const here = onThisPc();
    if (!view.changed.length) {
      return html`<cd-section heading=${t('changed')}><cd-empty heading=${t('nothingYet')} text=${here ? t('nothingText') : ''} .actions=${here ? this.#starters(view) : null}></cd-empty></cd-section>`;
    }
    const row = (/** @type {{ at: Spot, first: number }} */ { at, first }) => {
      const key = spotName(view, at, this.keys);
      const [what, before] = [numberAt(view, at), first].map((n) => doing(view, n, at, this.keys).text);
      return html`<cd-item icon=${this.#how(view, at) ? 'sliders' : 'k-keyboard'} heading=${t('now', { key, what })} description=${t('wasOn', { layer: layerName(view, at.layer), first: before })}
        .after=${here ? html`<cd-button small icon="undo" label=${t('back')} full-label=${t('backNamed', { key })} ?disabled=${this.#still}
          @click=${() => this.#change([{ at, was: numberAt(view, at), to: first }])}></cd-button>` : null}></cd-item>`;
    };
    return html`<cd-section heading=${t('changed')} help=${t('since', { date: this.#since() })} .actions=${here
      ? html`<cd-button icon="reset" label=${t('backAll')} ?disabled=${this.#still} @click=${() => this.#backAll()}></cd-button>` : null}>
      <cd-list label=${t('changed')}>${repeat(view.changed, (c) => JSON.stringify(c.at), row)}</cd-list>
    </cd-section>`;
  }

  /** The keys aren't as Candela left them. @param {Stored} view */
  #elsewhere(view) {
    if (!view.elsewhere) return nothing;
    return html`<cd-note tone="warn" heading=${t('elsewhere', { n: view.elsewhere })} text=${t('elsewhereText')}>${onThisPc() ? html`<cd-toolbar>
      <cd-button small primary label=${t('putLast')} ?disabled=${this.#still} @click=${() => this.#restore('last')}></cd-button>
      <cd-button small label=${t('keep')} ?disabled=${this.#still} @click=${() => this.#restore('keep')}></cd-button></cd-toolbar>` : nothing}</cd-note>`;
  }

  render() {
    const [e, view] = [this.error, this.view];
    if (e?.missing) return html`<cd-note text=${t('older')}></cd-note>`;
    if (e && !this.#away) {
      return html`<cd-note tone="bad" heading=${t('couldnt')} text=${e.message}><cd-button small label=${t('tryAgain')}
        @click=${() => (this.keyboards ? this.#read() : this.#open())}></cd-button></cd-note>`;
    }
    if (this.keyboards && !this.keyboards.length) {
      return html`<cd-empty heading=${t('none')} text=${t('noneText')} .actions=${html`<cd-button label=${t('modules')} href="#/modules"></cd-button>
        <cd-button label=${t('layouts')} href="#/keyboard/layouts"></cd-button>`}></cd-empty>`;
    }
    const away = this.#away ? html`<cd-note live tone="warn" heading=${t('away', { name: this.#keyboard?.name ?? '' })} text=${t('awayText')}></cd-note>` : nothing;
    if (!view) return this.#away ? html`<cd-toolbar>${this.#picker()}</cd-toolbar>${away}` : html`<cd-toolbar text=${t('loading')}></cd-toolbar>`;
    return html`${away}${onThisPc() ? nothing : html`<cd-note text=${t('otherPc')}></cd-note>`}
      ${this.#elsewhere(view)}${this.#drawing(view)}${this.#changed(view)}`;
  }
}
customElements.define('cd-keyboard-stored', CdKeyboardStored);
