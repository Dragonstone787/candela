// @ts-check
// <cd-file-drop>: a zone to drop a file on, which is also a button that opens one.
//
//   <cd-file-drop label="Open a .json or .vsix file" accept=".json,.vsix" max-size="20000000"
//     help="From VS Code, the Marketplace or Open VSX. Only the colours are used."
//     @change=${(e) => importTheme(e.target.files[0])}></cd-file-drop>
//
// API
// - `label`: what to open, the zone's title (and the button's name). `help`: the
//   line under it, inside the zone. `status` and `error` show under the zone, as on
//   every kit control (control.js): `status` for "Reading…", `error` for what the
//   page found wrong in the file ("Not a colour theme").
// - `accept`: as a file input takes it (".json,.vsix", "image/*"). A file that
//   isn't one is turned away with a message; so is one over `max-size` (bytes),
//   and more than one file without `multiple`.
// - `files`: the files taken (File[]). They are listed under the zone until the
//   page sets `files` to [].
// - Events (bubbling): `change` once files are taken; `reject` when some are
//   turned away, `detail: { files, reason: 'type' | 'size' | 'count', message }`.
// - `drag` (reflected) is the state while files are dragged: "window" (somewhere
//   over the page: the zone shows where to drop), "over", "wrong" (over the zone,
//   and the type is wrong, as far as a drag tells), or "". The kit page sets it to
//   show the looks.
// - While it is in the page, a file dropped beside the zone does nothing (instead
//   of the browser leaving the page to show the file).

import { icon } from '../base/element.js';
import { CdControl } from './control.js';
import { html, nothing } from '../base/lit.js';
import { acceptText, fileFits, parseAccept, typeFits } from '../lib/accept.js';
import { fmtBytes } from '../lib/capture.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.file-drop', {
  open: 'Choose a file, or drop it here',
  openMany: 'Choose files, or drop them here',
  release: 'Drop to open',
  wrong: 'Wrong file type',
  use: 'Use {kinds}.',
  // {kinds}: file endings (".json or .csv").
  wrongType: '{name} isn’t a {kinds} file.',
  // {kinds}: a family of files ("image").
  wrongFamily: '{name} isn’t an {kinds} file.',
  tooBig: '{name} is {size}; the most is {most}.',
  oneOnly: 'One file at a time.',
  taken: 'Opened',
});

/** Whether a drag carries files (not text or a part of the page). @param {DragEvent} e */
const carriesFiles = (e) => !!e.dataTransfer && [...e.dataTransfer.types].includes('Files');

export class CdFileDrop extends CdControl {
  static properties = {
    accept: {},
    multiple: { type: Boolean },
    maxSize: { type: Number, attribute: 'max-size' },
    files: { attribute: false },
    // Reflected while files are dragged; no attribute otherwise.
    drag: { reflect: true, converter: { toAttribute: (/** @type {string} */ v) => v || null, fromAttribute: (/** @type {string | null} */ v) => v ?? '' } },
    told: { state: true },
  };

  /** @type {ReturnType<typeof setTimeout> | undefined} */
  #idle;

  constructor() {
    super();
    this.accept = '';
    this.multiple = false;
    /** Bytes; 0: any size. */
    this.maxSize = 0;
    /** @type {File[]} */
    this.files = [];
    /** @type {'' | 'window' | 'over' | 'wrong'} */
    this.drag = '';
    /** Why files were turned away. */
    this.told = '';
  }

  /** The zone: the button. */
  get control() {
    return /** @type {HTMLElement | null} */ (this.querySelector('.kit-drop'));
  }

  connectedCallback() {
    super.connectedCallback();
    const signal = this.life;
    // Files dragged anywhere over the page: show where they go, and keep a drop
    // beside the zone from opening the file in the tab.
    window.addEventListener('dragover', (e) => {
      if (!carriesFiles(e) || this.disabled) return;
      e.preventDefault();
      const zone = e.target instanceof Element && e.target.closest('[data-part="file-drop"]');
      if (!zone && e.dataTransfer) e.dataTransfer.dropEffect = 'none';
      if (!this.drag) this.drag = 'window';
      clearTimeout(this.#idle);
      // A drag sends dragover every few frames; when they stop, it has left or ended.
      this.#idle = setTimeout(() => { this.drag = ''; }, 250);
    }, { signal });
    window.addEventListener('drop', (e) => {
      if (!carriesFiles(e)) return;
      const zone = e.target instanceof Element && e.target.closest('[data-part="file-drop"]');
      if (!zone) e.preventDefault();
      clearTimeout(this.#idle);
      this.drag = '';
    }, { signal });
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    clearTimeout(this.#idle);
    this.drag = '';
  }

  /** @param {DragEvent} e */
  #over(e) {
    if (!carriesFiles(e)) return;
    e.preventDefault();
    if (this.disabled) {
      if (e.dataTransfer) e.dataTransfer.dropEffect = 'none';
      return;
    }
    const accept = parseAccept(this.accept);
    const items = [...(e.dataTransfer?.items ?? [])].filter((i) => i.kind === 'file');
    const fits = items.map((i) => typeFits(i.type, accept));
    const wrong = (!this.multiple && items.length > 1) || (fits.length > 0 && fits.every((f) => f === false));
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
    this.drag = wrong ? 'wrong' : 'over';
  }

  /** @param {DragEvent} e */
  #leave(e) {
    const to = /** @type {Node | null} */ (e.relatedTarget);
    if (to && /** @type {Element} */ (e.currentTarget).contains(to)) return;
    if (this.drag === 'over' || this.drag === 'wrong') this.drag = 'window';
  }

  /** @param {DragEvent} e */
  #drop(e) {
    if (!carriesFiles(e)) return;
    e.preventDefault();
    clearTimeout(this.#idle);
    this.drag = '';
    if (!this.disabled) this.take([...(e.dataTransfer?.files ?? [])]);
  }

  #choose() {
    if (this.disabled) return;
    /** @type {HTMLInputElement | null} */ (this.querySelector('.kit-drop-input'))?.click();
  }

  /** @param {Event} e */
  #chosen(e) {
    const input = /** @type {HTMLInputElement} */ (e.target);
    e.stopPropagation();
    const files = [...(input.files ?? [])];
    // The same file chosen again is a new choice.
    input.value = '';
    this.take(files);
  }

  /**
   * Takes files as a drop or the chooser gives them: checks them, keeps the ones
   * that fit and tells about the rest.
   * @param {File[]} files
   */
  take(files) {
    if (!files.length) return;
    const accept = parseAccept(this.accept);
    /** @type {{ reason: 'type' | 'size' | 'count', message: string } | null} */
    let turned = null;
    let ok = files;
    if (!this.multiple && files.length > 1) {
      turned = { reason: 'count', message: t('oneOnly') };
      ok = [];
    } else {
      const wrongType = ok.find((f) => !fileFits(f, accept));
      if (wrongType) turned = { reason: 'type', message: t(acceptText(accept).startsWith('.') ? 'wrongType' : 'wrongFamily', { name: wrongType.name, kinds: acceptText(accept) }) };
      ok = ok.filter((f) => fileFits(f, accept));
      const big = this.maxSize > 0 ? ok.find((f) => f.size > this.maxSize) : undefined;
      if (big && !turned) turned = { reason: 'size', message: t('tooBig', { name: big.name, size: fmtBytes(big.size), most: fmtBytes(this.maxSize) }) };
      if (this.maxSize > 0) ok = ok.filter((f) => f.size <= this.maxSize);
    }
    this.told = turned?.message ?? '';
    if (turned) {
      const away = files.filter((f) => !ok.includes(f));
      this.dispatchEvent(new CustomEvent('reject', { bubbles: true, detail: { files: away, ...turned } }));
    }
    if (ok.length) {
      this.files = ok;
      this.emit('change');
    }
  }

  /** The help in the zone, what is wrong, and the status. */
  describedBy() {
    const id = this.controlId;
    const ids = [];
    if (this.help) ids.push(`${id}-help`);
    if (this.told) ids.push(`${id}-told`);
    if (this.error) ids.push(`${id}-error`);
    if (this.status) ids.push(`${id}-status`);
    return ids.length ? ids.join(' ') : nothing;
  }

  render() {
    const id = this.controlId;
    const accept = parseAccept(this.accept);
    const title = this.drag === 'over' ? t('release') : this.drag === 'wrong' ? t('wrong') : this.label || (this.multiple ? t('openMany') : t('open'));
    const hint = this.drag === 'wrong' && accept.length ? t('use', { kinds: acceptText(accept) }) : this.help;
    return html`<button type="button" class="kit-drop" id=${id} data-part="file-drop" ?disabled=${this.disabled}
        aria-labelledby=${`${id}-title`} aria-describedby=${this.describedBy()} aria-invalid=${this.error || this.told ? 'true' : nothing}
        @click=${() => this.#choose()}
        @dragenter=${(/** @type {DragEvent} */ e) => this.#over(e)} @dragover=${(/** @type {DragEvent} */ e) => this.#over(e)}
        @dragleave=${(/** @type {DragEvent} */ e) => this.#leave(e)} @drop=${(/** @type {DragEvent} */ e) => this.#drop(e)}>
        ${icon(this.drag === 'wrong' ? 'warn' : 'upload')}
        <span class="kit-drop-title" id=${`${id}-title`}>${title}</span>
        ${hint ? html`<span class="kit-drop-hint" id=${`${id}-help`}>${hint}</span>` : nothing}
      </button>
      <input type="file" class="kit-drop-input vh" tabindex="-1" aria-hidden="true" accept=${this.accept || nothing}
        ?multiple=${this.multiple} ?disabled=${this.disabled} @change=${(/** @type {Event} */ e) => this.#chosen(e)}
        @input=${(/** @type {Event} */ e) => e.stopPropagation()}>
      ${this.files.length ? html`<ul class="kit-drop-files" aria-label=${t('taken')}>${this.files.map((f) => html`<li>${icon('check')}<span class="kit-drop-name">${f.name}</span><span class="kit-drop-size">${fmtBytes(f.size)}</span></li>`)}</ul>` : nothing}
      <div class="kit-drop-told" role="alert">${this.told ? html`<p class="field-error" id=${`${id}-told`}>${this.told}</p>` : nothing}</div>
      ${this.error ? html`<p class="field-error" id=${`${id}-error`}>${this.error}</p>` : nothing}
      ${this.status ? html`<p class="kit-status" id=${`${id}-status`}>${this.status}</p>` : nothing}`;
  }
}
customElements.define('cd-file-drop', CdFileDrop);
