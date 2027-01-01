// @ts-check
// <cd-keymap>: the user's whole keyboard, drawn in its own size with its extra keys, to
// show what each key does and to pick one (the Keybinds page's Hotkeys and Keys).
//
//   <cd-keymap label="Your keyboard" .board=${boardOf(kind, keys)} .marks=${{
//     KeyL: { icon: 'lighting', text: 'Ctrl+Alt+L: Lighting on or off' },
//   }} @key=${(e) => pick(e.detail.id)}></cd-keymap>
//
// API
// - `board`: the keys and where they are (lib/board.js, Board).
// - `marks`: what a key does, by its id: `{ text, icon?, label?, count?, word?, tone?,
//   color?, corner?, items? }`. `text` says it to screen readers and as a tooltip; `icon`
//   (or `count`, for more than one) shows under what stands on the key; `word`, a short
//   name of what it does, under it on as many lines as the key has room for (two at most,
//   broken at spaces; cut with "…" only then, and left out where only a stub would remain:
//   lib/board.js, keyLines); `label` takes that one's place;
//   `tone` is "" (marked), "plain" (nothing special), "faint" (what another layer says,
//   or nothing), "changed" or "warn", and for a key test "down" (filled: down now) or
//   "was" (outlined with a tick: pressed before); `color` (1 to 8, the theme's series colours) draws a
//   marked key in that colour instead of the accent (a game's group of actions);
//   `short` a shorter word for when `word` would be cut;
//   `corner` puts a small mark in its top right corner (it also has one of Candela's
//   hotkeys); `sign` is a small word in its top left corner (the modifiers a game's
//   binding on it holds, "⇧" or "Ctrl"); `items` is a menu (kit/menu.js) that opens from the key.
// - `pickable`: a function that says whether a key can be picked; the others are drawn
//   for orientation (each with its id as `data-id`, the keys that can be picked have it as
//   `data-key`). Without it, all can.
// - `picked`: the id of the key that is picked, if the owner keeps one.
// - `down`: the ids of the keys that are held on the device itself now: drawn filled.
// - `label` names the drawing for screen readers. `disabled`: it only shows. `shows`: it
//   only shows, with no key to focus or pick, hidden from screen readers (what owns it
//   says what is on it): a key test's.
// - `key` (bubbling) tells listeners which key was picked: `detail` is `{ id }`. A key
//   with `items` opens its menu instead.
//
// One tab stop: the arrow keys, Home and End move between the keys, Enter and Space
// pick. As wide as there is room, up to a real key's size; where a key would get too
// small to hit it scrolls sideways.

import { CdElement, icon } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { keyLines, nextOn } from '../lib/board.js';
import { watchSize } from './clock.js';
import { messages } from '../lib/i18n.js';
import './menu.js';

/** @typedef {import('../lib/board.js').BoardKey} BoardKey */
/**
 * @typedef {{ text?: string, icon?: string, label?: string, count?: number, word?: string, tone?: '' | 'plain' | 'faint' | 'changed' | 'warn' | 'down' | 'was',
 *   color?: number, corner?: boolean, sign?: string, short?: string, items?: import('./menu.js').MenuItem[] }} Mark
 */

/** The words it says, in one place for translations. */
const t = messages('shell.kit.keymap', {
  marked: '{key}: {text}',
});

/** The ways the keys of the keyboard move the focus. @type {Record<string, 'left' | 'right' | 'up' | 'down' | 'first' | 'last'>} */
const WAYS = { ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down', Home: 'first', End: 'last' };

export class CdKeymap extends CdElement {
  static properties = {
    board: { attribute: false },
    marks: { attribute: false },
    pickable: { attribute: false },
    picked: {},
    down: { attribute: false },
    label: {},
    disabled: { type: Boolean, reflect: true },
    shows: { type: Boolean, reflect: true },
    at: { state: true },
    menu: { state: true },
  };

  constructor() {
    super();
    /** @type {import('../lib/board.js').Board | null} */
    this.board = null;
    /** @type {Record<string, Mark>} */
    this.marks = {};
    /** @type {((key: BoardKey) => boolean) | null} */
    this.pickable = null;
    this.picked = '';
    /** @type {string[]} */
    this.down = [];
    this.label = '';
    this.disabled = false;
    this.shows = false;
    /** The key Tab leads to. */
    this.at = '';
    /** The key whose menu is open last. */
    this.menu = '';
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'keyboard';
  }

  updated() {
    this.#watchKeys();
    this.#fitWords();
  }

  /** The drawing whose size is watched, and the stay in the page it is watched for. @type {{ drawing: Element, life: AbortSignal } | null} */
  #watched = null;

  /**
   * The keys grow and shrink with the room, and a finger gets larger ones than a mouse:
   * whenever their size changes, their words are fitted again. The drawing is as wide as
   * its keys, so its width says so; the element's own stays where the drawing scrolls.
   */
  #watchKeys() {
    const drawing = this.querySelector('.kit-keymap');
    const life = this.life;
    if (!drawing || (this.#watched?.drawing === drawing && this.#watched.life === life)) return;
    this.#watched = { drawing, life };
    let width = drawing.getBoundingClientRect().width;
    watchSize(drawing, (e) => {
      if (Math.abs(e.contentRect.width - width) < 1) return;
      width = e.contentRect.width;
      this.#fitWords();
    }, life);
  }

  /** A canvas to measure words with. @type {CanvasRenderingContext2D | null} */
  #ruler = null;

  /**
   * Each key's word on the lines it has room for: as wide as the key, under what stands
   * on it. Measured, as the key's size follows the room there is.
   */
  #fitWords() {
    const spans = /** @type {HTMLElement[]} */ ([...this.querySelectorAll('.kit-keymap-word')]);
    if (!spans.length) return;
    this.#ruler ||= document.createElement('canvas').getContext('2d');
    const ruler = this.#ruler;
    if (!ruler) return;
    const style = getComputedStyle(spans[0]);
    ruler.font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
    const line = parseFloat(style.lineHeight) || parseFloat(style.fontSize) * 1.2;
    // All sizes first, then the words: one layout for the whole drawing.
    const room = spans.map((span) => {
      const key = /** @type {HTMLElement} */ (span.parentElement);
      const label = key.querySelector('.kit-keymap-label, .i');
      const top = label ? label.getBoundingClientRect().bottom - key.getBoundingClientRect().top : 0;
      // From under what stands on the key to the word's place at the bottom (1 px above the edge).
      return { span, width: span.clientWidth, lines: Math.min(2, Math.floor((key.clientTop + key.clientHeight - 1 - top) / line)) };
    });
    const measure = (/** @type {string} */ x) => ruler.measureText(x).width;
    for (const { span, width, lines } of room) {
      const text = span.dataset.word ?? '';
      const short = span.dataset.short ?? '';
      const fit = `${text}|${short}|${width}|${lines}`;
      if (span.dataset.fit === fit) continue;
      span.dataset.fit = fit;
      if (width <= 0 || lines <= 0) {
        span.textContent = '';
        continue;
      }
      // Cut short, the action's shorter name instead, where it has one that fits.
      const full = keyLines(text, width, measure, lines);
      const cut = !full.length || full.some((l) => l.endsWith('…'));
      const brief = cut && short ? keyLines(short, width, measure, lines) : [];
      span.textContent = (brief.length && !brief.some((l) => l.endsWith('…')) ? brief : full).join('\n');
    }
  }

  /** The keys that can be picked. */
  get #keys() {
    return (this.board?.keys ?? []).filter((k) => !this.pickable || this.pickable(k));
  }

  /** @param {string} id @returns {HTMLElement | null} */
  #button(id) {
    return this.querySelector(`[data-key="${CSS.escape(id)}"]`);
  }

  /** @param {string} id */
  async #focus(id) {
    this.at = id;
    await this.updateComplete;
    this.#button(id)?.focus();
  }

  /** @param {string} id */
  async #pick(id) {
    if (this.disabled) return;
    this.at = id;
    if (this.marks[id]?.items) {
      this.menu = id;
      await this.updateComplete;
      /** @type {import('./menu.js').CdMenu} */ (this.querySelector('cd-menu')).toggle(/** @type {HTMLElement} */ (this.#button(id)));
      return;
    }
    this.dispatchEvent(new CustomEvent('key', { detail: { id }, bubbles: true }));
  }

  /** @param {KeyboardEvent} e */
  #keydown(e) {
    if (e.ctrlKey || e.altKey || e.metaKey || !WAYS[e.key] || !this.contains(/** @type {Node} */ (e.target))) return;
    e.preventDefault();
    this.#focus(nextOn(this.#keys, this.at, WAYS[e.key]));
  }

  /** The key Tab leads to is one there is. */
  willUpdate() {
    const keys = this.#keys;
    if (keys.length && !keys.some((k) => k.id === this.at)) this.at = keys.find((k) => k.id === this.picked)?.id ?? keys[0].id;
  }

  /** @param {FocusOptions} [opts] */
  focus(opts) {
    this.#button(this.at)?.focus(opts);
  }

  /** @param {BoardKey} k */
  #key(k) {
    const mark = this.marks[k.id];
    const tone = mark ? mark.tone || 'marked' : 'plain';
    const label = mark?.label ?? k.label;
    const count = (mark?.count ?? 0) > 1;
    // Words too long for one line of a small key stand under each other, as on a real one,
    // unless what the key does needs the room.
    const words = label.length > 6 && k.w < 1.5 && !count && !mark?.icon && !mark?.word ? label.split(' ') : [label];
    const len = Math.max(1, ...words.map((w) => w.length));
    const place = `--x: ${k.x}; --y: ${k.y}; --w: ${k.w}; --h: ${k.h}; --step: ${k.step ?? 0}; --turn: ${k.turn ?? 0}deg; --len: ${len}`;
    const cls = ['kit-keymap-key', k.step && 'step', k.round && 'round'].filter(Boolean).join(' ');
    const face = html`${k.icon && !mark?.label ? icon(k.icon) : html`<span class=${words.length > 1 ? 'kit-keymap-label lines' : 'kit-keymap-label'}>${label}</span>`}${count
      ? html`<span class="kit-keymap-mark">${mark?.count}</span>` : mark?.icon ? html`<span class="kit-keymap-mark">${icon(mark.icon)}</span>`
      : mark?.word ? html`<span class="kit-keymap-word" aria-hidden="true" data-word=${mark.word} data-short=${mark.short || nothing}></span>` : nothing}${mark?.corner ? html`<span class="kit-keymap-corner"></span>` : nothing}${mark?.sign
      ? html`<span class="kit-keymap-sign" aria-hidden="true">${mark.sign}</span>` : nothing}`;
    const color = mark?.color && tone === 'marked' ? String(mark.color) : nothing;
    if (this.shows) return html`<span class=${cls} data-key=${k.id} data-tone=${tone} .style=${place}>${face}</span>`;
    if (this.pickable && !this.pickable(k)) {
      return html`<span class=${`${cls} other`} data-id=${k.id} data-tone=${tone} data-color=${color} title=${mark?.text ?? nothing} aria-hidden="true" .style=${place}>${face}</span>`;
    }
    // A key that does what stands on it says so once.
    const name = mark?.text && mark.text !== k.name ? t('marked', { key: k.name, text: mark.text }) : k.name;
    return html`<button type="button" class=${cls} data-key=${k.id} data-tone=${tone} ?data-down=${this.down.includes(k.id)} data-color=${color} .style=${place} title=${mark?.text ?? nothing}
      tabindex=${this.at === k.id ? '0' : '-1'} ?disabled=${this.disabled} aria-label=${name} aria-haspopup=${mark?.items ? 'menu' : nothing}
      aria-pressed=${this.picked === k.id ? 'true' : nothing} @click=${() => this.#pick(k.id)}>${face}</button>`;
  }

  render() {
    const board = this.board;
    if (!board) return nothing;
    const open = this.marks[this.menu];
    if (this.shows) {
      return html`<div class="kit-keymap-scroll" aria-hidden="true">
        <div class="kit-keymap" .style=${`--cols: ${board.w}; --rows: ${board.h}`}>${repeat(board.keys, (k) => k.id, (k) => this.#key(k))}</div>
      </div>`;
    }
    return html`<div class="kit-keymap-scroll">
        <div class="kit-keymap" role="group" aria-label=${this.label || nothing} .style=${`--cols: ${board.w}; --rows: ${board.h}`}
          @keydown=${(/** @type {KeyboardEvent} */ e) => this.#keydown(e)}>${repeat(board.keys, (k) => k.id, (k) => this.#key(k))}</div>
      </div>
      <cd-menu label=${board.keys.find((k) => k.id === this.menu)?.name ?? ''} .items=${open?.items ?? []}></cd-menu>`;
  }
}
customElements.define('cd-keymap', CdKeymap);
