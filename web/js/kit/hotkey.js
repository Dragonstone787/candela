// @ts-check
// <cd-hotkey>: a key that works from any program (the hotkeys of the Keybinds page, the
// display's show/hide key), set by pressing it.
//
//   <cd-hotkey label="Key" .value=${hotkey.key} .sign=${hotkey.sign} except=${hotkey.id}
//     @change=${(e) => save(e.target.value)}></cd-hotkey>
//
// API
// - What every kit control takes (control.js): label, hide-label, help, status,
//   error (what the service said when it was saved), disabled, layout="row".
// - `value`: the key as the service writes it ("Ctrl+Shift+O"); "" for none. `sign`:
//   what stands on it, where that name doesn't say ("Ö" for "Oem3").
// - `except`: the id of the hotkey it is for, which may have the key already ("osd" is
//   the display's).
// - `takeover`: a key another hotkey has can be set as well; the owner says so before it
//   saves. Without it such a key is refused, with what it is for.
// - `modifiers`: a button each for Ctrl, Alt, Shift and Win under the field, to add one
//   that can't be pressed with the key: a browser keeps Ctrl+W, a phone has none.
// - `required`: it always has a key (no ×, and Backspace clears nothing).
// - `press`: it is a key for Candela to press, not one that is a hotkey: any key of a
//   keyboard will do, alone too, but none of Candela's own hotkeys. Escape is a key like
//   the others then, and so is Shift, pressed and let go alone; Tab and a click elsewhere
//   keep the key it had.
// - `service`: who says which key was pressed (lib/hotkey.js, hotkeyService), and of
//   keys no browser sees, a keyboard's G keys or its knob, that they were.
// - `mouse`: a press of the mouse's middle, back or forward button, wherever the pointer
//   is, is taken as the key while it records, with the modifiers held. The browser
//   does nothing of its own with that press (no scrolling, no going back); the left
//   button goes on starting and ending the recording.
// - Events (bubbling): `input` and `change` when a key is set or cleared; `found` is
//   then what the service said of it (lib/hotkey.js, Checked), null for no key.
//
// A click, Enter or Space starts the recording, and so does record(): "Press the
// keys…"; the modifiers held show as they are pressed, and a key with them sets it.
// Candela's own hotkeys do nothing meanwhile, so one of them can be pressed too. Escape
// keeps the key it had; Backspace or Delete alone clears it; Tab and a click elsewhere
// stop. A key that can't be a hotkey is said at once, and the recording goes on. The
// field is a toggle button, pressed while it records; its name says the key.
//
// <cd-keys value="Ctrl+Alt+Oem3" sign="Ö"></cd-keys> only shows a key. With `parts` it shows
// keys held together as they are named already, a word among them where something else
// is held with them (a game's Ctrl with a mouse button):
//   <cd-keys .parts=${[{ text: 'Ctrl' }, { text: 'Mouse back', word: true }]}></cd-keys>

import { CdControl } from './control.js';
import './button.js';
import { html, nothing } from '../base/lit.js';
import { CdElement, icon } from '../base/element.js';
import { actionText } from '../lib/actions.js';
import { MODIFIER_NAMES, MOUSE_BUTTONS, clicked, hotkeyParts, hotkeyService, hotkeyText, hotkeyWords, keyWord, mayComeTwice, pressed, toggled } from '../lib/hotkey.js';
import { messages } from '../lib/i18n.js';

/** @typedef {import('../lib/hotkey.js').Checked} Checked @typedef {import('../lib/hotkey.js').Pressed} Pressed */

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.hotkey', {
  none: 'None',
  press: 'Press the keys…',
  how: 'Press it, then the keys you want. Escape keeps the key it had.',
  howClear: 'Press it, then the keys you want. Escape keeps the key it had; Backspace removes it.',
  recording: 'Press the keys.',
  // The key's name with the control's label: "Show the overlay: Ctrl+Shift+O".
  name: '{label}: {key}',
  clearFor: 'No key for {label}',
  clear: 'No key',
  with: 'Together with the key',
  // Why a key can't be a hotkey.
  types: '{key} types something, so it needs Ctrl, Alt or Win as well.',
  alone: 'Every program uses {key}, so it needs Ctrl, Alt, Shift or Win as well.',
  debugger: 'Windows keeps {key} for debuggers. Choose another key.',
  windows: '{key} belongs to Windows. Choose another key.',
  break: 'With Ctrl, the keyboard sends Break instead of {key}, so the hotkey would never come. Choose another key, or leave out Ctrl.',
  unknown: 'Candela can’t use this key. Choose another one.',
  usedBy: '{key} is already the key for “{by}”. Choose another one.',
  // Of a key for Candela to press.
  howPress: 'Press it, then the keys you want. Tab keeps the key it had.',
  unpressable: 'Candela can’t press {key}. Choose another one.',
  own: '{key} is one of Candela’s own hotkeys, so Candela can’t press it. Choose another one.',
});

/** Candela's hotkeys stay still for this long, and then a recording nobody ended stops. */
const PAUSE_S = 60;
/** A media key the keyboard tells of comes from Windows as well within this time, if at all. */
const TWICE_MS = 200;

/**
 * Keys as they stand on a keyboard, joined by "+"; a word is no key cap.
 * @param {(string | { text: string, word?: boolean })[]} words @param {boolean} [more]  A key is still to come.
 */
const drawn = (words, more = false) => words.map((word, i) => html`${typeof word === 'string' || !word.word ? html`<kbd>${typeof word === 'string' ? word : word.text}</kbd>`
  : html`<span class="kit-hotkey-word">${word.text}</span>`}${i < words.length - 1 || more ? html`<span class="kit-hotkey-plus">+</span>` : nothing}`);

/** A key with its modifiers, to look at. */
export class CdKeys extends CdElement {
  static properties = {
    value: {},
    sign: {},
    parts: { attribute: false },
  };

  constructor() {
    super();
    /** As the service writes it: "Ctrl+Alt+Oem3". */
    this.value = '';
    /** What stands on it, where that doesn't say. @type {string | null} */
    this.sign = null;
    /** Instead of `value`: the parts as they are called, words marked. @type {{ text: string, word?: boolean }[] | null} */
    this.parts = null;
  }

  render() {
    return drawn(this.parts ?? hotkeyWords(this.value, this.sign));
  }
}
customElements.define('cd-keys', CdKeys);

export class CdHotkey extends CdControl {
  static properties = {
    value: {},
    sign: {},
    except: {},
    takeover: { type: Boolean },
    modifiers: { type: Boolean },
    required: { type: Boolean },
    mouse: { type: Boolean },
    press: { type: Boolean },
    service: { attribute: false },
    recording: { state: true },
    held: { state: true },
    tried: { state: true },
    told: { state: true },
    added: { state: true },
  };

  /** Goes up with every key pressed and when the recording ends: an answer from before counts no more. */
  #turn = 0;
  /** Whether the service is being asked about the key pressed last. */
  #asking = false;
  #timer = 0;
  /** Ends the wait for keys no browser sees. @type {AbortController | null} */
  #waiting = null;
  /** The modifier that went down last, with no other key since. */
  #lone = '';
  /** When the browser saw a key last. */
  #seen = -Infinity;
  /** Ends the watch for the mouse's buttons. @type {AbortController | null} */
  #clicks = null;

  constructor() {
    super();
    this.value = '';
    /** @type {string | null} */
    this.sign = null;
    this.except = '';
    this.takeover = false;
    this.modifiers = false;
    this.required = false;
    this.mouse = false;
    this.press = false;
    /** @type {typeof hotkeyService} */
    this.service = hotkeyService;
    /** What the service said of the key set last. @type {Checked | null} */
    this.found = null;
    this.recording = false;
    /** While recording: the modifiers held now. @type {string[]} */
    this.held = [];
    /** While recording: the key pressed last, in words, when it was refused. @type {string[]} */
    this.tried = [];
    /** Why it was. */
    this.told = '';
    /** The modifiers added with their buttons while there is no key yet. @type {string[]} */
    this.added = [];
  }

  disconnectedCallback() {
    this.#stop();
    super.disconnectedCallback();
  }

  /** Starts the recording. */
  record() {
    if (this.disabled || this.recording) return;
    this.recording = true;
    this.held = this.added;
    this.tried = [];
    this.told = '';
    this.#pause(PAUSE_S);
    this.#timer = window.setTimeout(() => this.#stop(), PAUSE_S * 1000);
    if (!this.press) this.#listen();
    if (this.mouse) this.#watchClicks();
    this.focus();
  }

  #stop() {
    if (!this.recording) return;
    this.#turn++;
    this.#asking = false;
    this.recording = false;
    clearTimeout(this.#timer);
    this.#waiting?.abort();
    this.#clicks?.abort();
    this.#pause(0);
  }

  /**
   * Takes a press of the middle, back or forward button while it records, and keeps the
   * browser from doing its own with it: scrolling at mousedown, going back or forward at
   * mouseup. That button's release is kept from the browser even once the key is set.
   */
  #watchClicks() {
    const { signal } = this.#clicks = new AbortController();
    const ours = (/** @type {MouseEvent} */ e) => e.button in MOUSE_BUTTONS;
    const keep = (/** @type {MouseEvent} */ e) => { e.preventDefault(); e.stopPropagation(); };
    window.addEventListener('mousedown', (e) => {
      if (!ours(e)) return;
      keep(e);
      this.#release(e.button);
      const key = clicked(e);
      if (key) this.#ask({ key: hotkeyParts([...this.added, key.key].join('+')).join('+') });
    }, { capture: true, signal });
    for (const type of ['mouseup', 'auxclick']) {
      window.addEventListener(type, (e) => { if (ours(/** @type {MouseEvent} */ (e))) keep(/** @type {MouseEvent} */ (e)); }, { capture: true, signal });
    }
  }

  /** Keeps the release of a button pressed while recording from the browser, until it came. @param {number} button */
  #release(button) {
    const done = new AbortController();
    const keep = (/** @type {Event} */ e) => {
      if (/** @type {MouseEvent} */ (e).button !== button) return;
      e.preventDefault();
      e.stopPropagation();
      // The auxclick comes right after the mouseup.
      if (e.type === 'mouseup') setTimeout(() => done.abort(), 0);
    };
    for (const type of ['mouseup', 'auxclick']) window.addEventListener(type, keep, { capture: true, signal: done.signal });
    // A release that never comes (the button was let go elsewhere) frees it after a while.
    setTimeout(() => done.abort(), PAUSE_S * 1000);
  }

  /** Takes the keys no browser sees, for as long as it records. */
  async #listen() {
    const { signal } = this.#waiting = new AbortController();
    while (!signal.aborted) {
      // Without an answer there are the keys the browser sees.
      const { key } = await this.service.heard(PAUSE_S, signal).catch(() => ({ key: null }));
      if (!key) return;
      if (mayComeTwice(key)) {
        await new Promise((resolve) => { setTimeout(resolve, TWICE_MS); });
        if (performance.now() - this.#seen < 2 * TWICE_MS) continue;
      }
      if (!signal.aborted) await this.#ask({ key: hotkeyParts([...this.added, key].join('+')).join('+') });
    }
  }

  /** @param {number} seconds */
  #pause(seconds) {
    // Without it, only a key that is a hotkey already can't be pressed here.
    this.service.pause(seconds).catch(() => {});
  }

  /** @param {Checked | null} found */
  #set(found) {
    this.#stop();
    this.told = '';
    this.added = [];
    this.found = found;
    const key = found?.key ?? '';
    if (key === this.value) return;
    this.value = key;
    this.sign = found?.sign ?? null;
    this.emit('input');
    this.emit('change');
  }

  /** × removes the key; the focus goes to the field, as × goes with the key. */
  async #clear() {
    this.#set(null);
    await this.updateComplete;
    this.control?.focus();
  }

  /** Asks what a key is, and takes it if it can be one. @param {Pressed} key */
  async #ask(key) {
    const turn = ++this.#turn;
    this.#asking = true;
    /** @type {Checked} */
    let found;
    try {
      found = await this.service.check(this.press ? { ...key, press: true } : this.except ? { ...key, except: this.except } : key);
    } catch (e) {
      if (turn !== this.#turn) return;
      this.#asking = false;
      this.told = /** @type {Error} */ (e).message;
      return;
    }
    if (turn !== this.#turn) return;
    this.#asking = false;
    this.told = this.#refusal(found);
    this.tried = this.told && found.key ? hotkeyWords(found.key, found.sign) : [];
    if (!this.told) this.#set(found);
  }

  /** Why a key can't be this one; '' when it can. @param {Checked} found */
  #refusal({ key, sign, problem, used_by: other }) {
    const name = hotkeyText(key ?? '', sign);
    if (problem) return t(problem, { key: name });
    return other && !this.takeover ? t('usedBy', { key: name, by: actionText(other.do, other.what, other.name) }) : '';
  }

  /** @param {KeyboardEvent} e */
  #keydown(e) {
    if (!this.recording) return;
    const { held, key } = pressed(e);
    if (e.key === 'Tab' && !held.length) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.repeat) return;
    this.#seen = performance.now();
    this.#lone = key ? '' : e.code;
    if (!held.length && e.key === 'Escape' && !this.press) {
      this.#stop();
      this.told = '';
    } else if (!held.length && !this.added.length && !this.required && (e.key === 'Backspace' || e.key === 'Delete')) {
      this.#set(null);
    } else if (!key) {
      // Another key is on its way: what is said of the one before counts no more.
      this.#turn++;
      this.#asking = false;
      this.#hold(held);
    } else if ('code' in key) {
      const added = (/** @type {string} */ name) => this.added.includes(name);
      this.#ask({ code: key.code, ctrl: key.ctrl || added('Ctrl'), alt: key.alt || added('Alt'), shift: key.shift || added('Shift'), win: key.win || added('Win') });
    } else {
      this.#ask({ key: [...this.added, key.key].join('+') });
    }
  }

  /** Shows the modifiers held. @param {string[]} held */
  #hold(held) {
    this.tried = [];
    this.held = MODIFIER_NAMES.filter((m) => held.includes(m) || this.added.includes(m));
  }

  /** @param {KeyboardEvent} e */
  #keyup(e) {
    if (!this.recording) return;
    const { held, key } = pressed(e);
    if (this.press && !key && e.code && e.code === this.#lone) {
      this.#lone = '';
      const has = (/** @type {string} */ name) => held.includes(name) || this.added.includes(name);
      this.#ask({ code: e.code, ctrl: has('Ctrl'), alt: has('Alt'), shift: has('Shift'), win: has('Win') });
      return;
    }
    // The keys come up while the service looks at them, and one it refused shows until
    // the next is pressed.
    if (!key && !this.tried.length && !this.#asking) this.#hold(held);
  }

  /** Adds a modifier to the key there is, or to the one pressed next. @param {string} name */
  #modifier(name) {
    if (this.value && !this.recording) {
      this.#ask({ key: toggled(this.value, name) });
      return;
    }
    this.added = MODIFIER_NAMES.filter((m) => this.added.includes(m) !== (m === name));
    if (this.recording) this.#hold([]);
    else this.record();
  }

  /** Ids of what describes the field: how it works, its own messages, then the control's. */
  describedBy() {
    const ids = [`${this.controlId}-how`];
    if (this.told) ids.push(`${this.controlId}-told`);
    const more = super.describedBy();
    if (more !== nothing) ids.push(more);
    return ids.join(' ');
  }

  #modifiers() {
    const on = this.recording ? this.held : this.value ? hotkeyParts(this.value) : this.added;
    // The focus stays in the field while it records: a click here must not end that.
    return html`<div class="kit-hotkey-with" role="group" aria-label=${t('with')} @pointerdown=${(/** @type {Event} */ e) => e.preventDefault()}>${MODIFIER_NAMES.map((name) => html`
      <cd-button small label=${keyWord(name)} pressed=${on.includes(name) ? 'true' : 'false'} ?disabled=${this.disabled} @click=${() => this.#modifier(name)}></cd-button>`)}</div>`;
  }

  render() {
    const key = String(this.value ?? '');
    const hint = (/** @type {string} */ text) => html`<span class="kit-hotkey-hint">${text}</span>`;
    const field = !this.recording ? (key ? drawn(hotkeyWords(key, this.sign)) : hint(t('none')))
      : this.tried.length ? drawn(this.tried)
      : this.held.length ? drawn(this.held.map(keyWord), true) : hint(t('press'));
    const keyText = this.recording ? t('recording') : key ? hotkeyText(key, this.sign) : t('none');
    const name = this.label ? t('name', { label: this.label, key: keyText }) : keyText;
    const clear = !this.required && !!key && !this.recording;
    const control = html`<span class="kit-hotkey">
        <button type="button" id=${this.controlId} class="kit-hotkey-key" data-part="input"
          aria-label=${name} aria-pressed=${this.recording ? 'true' : 'false'}
          aria-describedby=${this.describedBy()}
          aria-invalid=${this.error || this.told ? 'true' : nothing} ?disabled=${this.disabled}
          @click=${() => (this.recording ? this.#stop() : this.record())}
          @keydown=${(/** @type {KeyboardEvent} */ e) => this.#keydown(e)}
          @keyup=${(/** @type {KeyboardEvent} */ e) => this.#keyup(e)}
          @blur=${() => { if (this.recording) { this.#stop(); this.told = ''; } }}>${field}</button>${clear
        ? html`<button type="button" class="icon-btn kit-hotkey-clear" aria-label=${this.label ? t('clearFor', { label: this.label }) : t('clear')} ?disabled=${this.disabled}
            @click=${() => this.#clear()}>${icon('x')}</button>` : nothing}
      </span>
      ${this.modifiers ? this.#modifiers() : nothing}
      <span class="vh" id=${`${this.controlId}-how`}>${this.press ? t('howPress') : this.required ? t('how') : t('howClear')}</span>
      <div class="kit-hotkey-told" role="alert">${this.told ? html`<p class="field-error" id=${`${this.controlId}-told`}>${this.told}</p>` : nothing}</div>`;
    return this.frame(control);
  }
}
customElements.define('cd-hotkey', CdHotkey);
