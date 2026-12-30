// @ts-check
// <cd-input>: a text field, with an icon in front when it helps: a name, an
// address, a search, a password or a token.
//
//   <cd-input label="Name" .value=${name} @change=${(e) => save(e.target.value)}></cd-input>
//   <cd-input type="search" label="Find a sensor" hide-label placeholder="Filter sensors"
//     @input=${(e) => filter(e.target.value)}></cd-input>
//
// API
// - What every kit control takes (control.js): label, hide-label, help, status,
//   error, disabled, layout="row".
// - `type`: "text" (the default); "search": a magnifier in front, × and Escape
//   empty it (Escape on an empty one goes on to close what it is in); "password":
//   a Show button beside it; "url" and "email": the keyboard a phone shows;
//   "time": a time of day, `HH:MM`.
// - `value`: the text, or null when `nullable` and empty. `input` (bubbling) at
//   each keystroke, `change` once the text counts: Enter, leaving the field, ×.
// - `private`: text that shouldn't be read off a shared screen (an address, a user
//   name; `private="parts"`: only while something in the text is private, as
//   lib/private.js finds it). A blurred stand-in lies over the field, whose own
//   text isn't drawn, until a click in the field or typing shows it (the focus
//   alone doesn't); leaving the field or the window hides it again. A disabled
//   field stays hidden. Not for passwords: `type="password"` is never read back.
// - `icon`: an icon of the sprite in front ("link", "folder"…).
// - `clearable`: a × that empties it while it has text (a search has one).
// - `placeholder`, `maxlength`, `required`, `readonly`, `autocomplete` ("off" by
//   default: "new-password" for a password to set), `inputmode`. No spelling
//   check: names, addresses and programs aren't words.
// - `size`: "s", "m" or "l" (96, 200, 360 px), else the width of its space.
//
// The box carries data-part="input". Its look (`.kit-box`, input.css) is also the
// box of <cd-number>.

import { CdControl } from './control.js';
import { html, live, nothing } from '../base/lit.js';
import { icon } from '../base/element.js';
import { messages } from '../lib/i18n.js';
import { hasPrivate, standIn } from '../lib/private.js';
import { secretTip } from './secret.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.input', {
  clear: 'Clear',
  show: 'Show',
  hide: 'Hide',
  showName: 'Show {label}',
  hideName: 'Hide {label}',
  showPassword: 'Show the password',
  hidePassword: 'Hide the password',
});

export class CdInput extends CdControl {
  static properties = {
    type: {},
    value: {},
    placeholder: {},
    icon: {},
    clearable: { type: Boolean },
    nullable: { type: Boolean },
    maxlength: { type: Number },
    required: { type: Boolean },
    readonly: { type: Boolean },
    autocomplete: {},
    inputmode: {},
    size: {},
    private: {},
    shown: { state: true },
  };

  constructor() {
    super();
    /** @type {'text' | 'search' | 'password' | 'url' | 'email' | 'time'} */
    this.type = 'text';
    /** @type {string | null} */
    this.value = '';
    this.placeholder = '';
    this.icon = '';
    this.clearable = false;
    this.nullable = false;
    /** @type {number | undefined} */
    this.maxlength = undefined;
    this.required = false;
    this.readonly = false;
    this.autocomplete = 'off';
    this.inputmode = '';
    /** @type {'' | 's' | 'm' | 'l'} */
    this.size = '';
    /** `true` (or the attribute alone) hides any text, "parts" only text with something private in it. @type {boolean | string | null} */
    this.private = false;
    /** A password shown as text, or private text shown. */
    this.shown = false;
  }

  /** @param {string} text */
  #take(text) {
    this.value = this.nullable && text.trim() === '' ? null : text;
  }

  /** @param {Event} e */
  #input(e) {
    e.stopPropagation();
    // Typing in it shows private text; what is typed is seen anyway.
    if (this.#private) this.shown = true;
    this.#take(/** @type {HTMLInputElement} */ (e.target).value);
    this.emit('input');
  }

  /** @param {Event} e */
  #change(e) {
    e.stopPropagation();
    this.#take(/** @type {HTMLInputElement} */ (e.target).value);
    this.emit('change');
  }

  /** Empties it, as × and Escape do; the focus stays in the field. */
  #clear() {
    const input = /** @type {HTMLInputElement | null} */ (this.control);
    if (input) input.value = '';
    this.#take('');
    this.emit('input');
    this.emit('change');
    input?.focus();
  }

  /** @param {KeyboardEvent} e */
  #key(e) {
    if (e.key !== 'Escape' || this.type !== 'search' || this.readonly) return;
    if (!/** @type {HTMLInputElement} */ (e.target).value) return;
    // The search empties; Escape doesn't also close the dialog or sheet around it.
    e.preventDefault();
    e.stopPropagation();
    this.#clear();
  }

  /** A click on the box beside the text (its icon, its padding) is a click in the field. @param {MouseEvent} e */
  #boxClick(e) {
    if (!(e.target instanceof Element) || e.target.closest('button')) return;
    if (!e.target.closest('input')) this.control?.focus();
    if (this.#private && !this.disabled) this.shown = true;
  }

  /** Whether the field takes private text at all. */
  get #private() {
    return this.private === '' || !!this.private;
  }

  /** Whether `text` is hidden now. @param {string} text */
  #hides(text) {
    return this.#private && !!text && (!this.shown || this.disabled) && (this.private !== 'parts' || hasPrivate(text));
  }

  render() {
    const search = this.type === 'search';
    const password = this.type === 'password';
    const text = this.value == null ? '' : String(this.value);
    const lead = this.icon || (search ? 'search' : '');
    const clear = (this.clearable || search) && !!text && !this.disabled && !this.readonly;
    const hidden = this.#hides(text);
    const cls = ['kit-box', 'kit-input', hidden && 'kit-private', this.size && `w-${this.size}`].filter(Boolean).join(' ');
    const control = html`<span class=${cls} data-part="input" @click=${(/** @type {MouseEvent} */ e) => this.#boxClick(e)}>${lead ? icon(lead) : nothing}<input
        id=${this.controlId} type=${password && this.shown ? 'text' : this.type} .value=${live(text)}
        placeholder=${this.placeholder || nothing}
        maxlength=${this.maxlength ?? nothing}
        inputmode=${this.inputmode || nothing}
        autocomplete=${this.autocomplete || nothing}
        spellcheck="false"
        ?required=${this.required} ?readonly=${this.readonly} ?disabled=${this.disabled}
        aria-label=${this.nameAttr()} aria-describedby=${this.describedBy()}
        aria-invalid=${this.error ? 'true' : nothing} title=${hidden && !this.disabled ? secretTip(false) : nothing}
        @blur=${() => { if (this.#private) this.shown = false; }}
        @input=${(/** @type {Event} */ e) => this.#input(e)}
        @change=${(/** @type {Event} */ e) => this.#change(e)}
        @keydown=${(/** @type {KeyboardEvent} */ e) => this.#key(e)}>${hidden
      ? html`<span class="kit-private-text" aria-hidden="true"><span class="kit-blur">${standIn(text)}</span></span>` : nothing}${clear
      ? html`<button type="button" class="kit-box-btn kit-input-clear" tabindex="-1" aria-label=${t('clear')}
          @click=${() => this.#clear()}>${icon('x')}</button>` : nothing}${password
      ? html`<button type="button" class="kit-box-btn kit-input-show" ?disabled=${this.disabled}
          aria-label=${this.shown
            ? this.label ? t('hideName', { label: this.label }) : t('hidePassword')
            : this.label ? t('showName', { label: this.label }) : t('showPassword')}
          aria-controls=${this.controlId}
          @click=${() => { this.shown = !this.shown; }}>${this.shown ? t('hide') : t('show')}</button>` : nothing}</span>`;
    return this.frame(control);
  }
}
customElements.define('cd-input', CdInput);
