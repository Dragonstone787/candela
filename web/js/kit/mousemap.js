// @ts-check
// <cd-mousemap>: a mouse from above, nose up, with its five buttons and the wheel's two
// turns, to show what each does and to pick one (beside <cd-keymap>: the Keyboard and
// mouse page's Hotkeys tab, and what a game's file says the mouse does).
//
//   <cd-mousemap label="Mouse" .marks=${{
//     MouseBack: { icon: 'profiles', text: 'Back button: Next profile' },
//   }} @button=${(e) => pick(e.detail.id)}></cd-mousemap>
//
// API
// - `marks`: what a part does, by its name: `MouseLeft`, `MouseRight`, `MouseMiddle` (the
//   wheel's press), `MouseBack`, `MouseForward`, `WheelUp`, `WheelDown`. A mark is
//   `{ text?, icon?, count?, tone?, color?, corner?, items? }`, as <cd-keymap> takes them:
//   `text` says it to screen readers and as a tooltip; `icon` (or `count`, for more than
//   one) shows on the part, no words (there is no room); `tone` is "" (marked), "plain",
//   "faint" or "warn"; `color` (1 to 8, the theme's series colours) draws a marked part in
//   that colour instead of the accent: its line and a light wash; `corner` puts a small
//   dot at its nose end (it also has one of Candela's hotkeys; what the keymap's corner
//   says); `items` is a menu (kit/menu.js) that opens from the part.
// - `pickable`: the parts that can be picked, by name. Without it the wheel's press and
//   the two side buttons, as hotkeys can have them: then the left and right buttons'
//   tooltip says why they can't. The wheel's turns are drawn only where they can be
//   picked or have a mark.
// - `picked`: the part that is picked, if the owner keeps one: drawn pressed.
// - `label` names the drawing for screen readers. `disabled`: it only shows, at its plain
//   size also on a touch screen.
// - `button` (bubbling) tells listeners which part was picked: `detail` is `{ id }`. A
//   part with `items` opens its menu instead.
//
// One tab stop: the arrow keys, Home and End move between the parts that can be picked,
// Enter and Space pick. Its size is fixed: it doesn't grow with the room there is.

import { CdElement, icon } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { keyWord } from '../lib/hotkey.js';
import { messages } from '../lib/i18n.js';
import './menu.js';

/**
 * What a part does.
 * @typedef {{ text?: string, icon?: string, count?: number, tone?: '' | 'plain' | 'faint' | 'warn', color?: number,
 *   corner?: boolean, items?: import('./menu.js').MenuItem[] }} MouseMark
 */

/** The words it says, in one place for translations. */
const t = messages('shell.kit.mousemap', {
  left: 'Left button',
  right: 'Right button',
  wheelUp: 'Wheel turned up',
  wheelDown: 'Wheel turned down',
  never: 'Every program needs the left and right buttons, so they can’t be hotkeys.',
  marked: '{button}: {text}',
});

/** Every part, in the order the arrow keys go: from the nose back. */
export const MOUSE_PARTS = /** @type {const} */ (['MouseLeft', 'WheelUp', 'MouseMiddle', 'WheelDown', 'MouseRight', 'MouseForward', 'MouseBack']);
/** The parts that can be picked unless the owner says: those hotkeys can have. */
export const MOUSE_PICKABLE = /** @type {const} */ (['MouseMiddle', 'MouseForward', 'MouseBack']);
/** The wheel's turns. */
const TURNS = ['WheelUp', 'WheelDown'];

/**
 * The drawing, in a box of 180 × 270 units: a mouse of 132 × 262, as long for its width as
 * most are (126 × 64 mm, say), with a flat nose, a slight waist and a wide back. The left
 * and right buttons and the thumb's follow its edge: their curves are cut from the
 * body's. The thumb's are drawn wider than they look from above, to be hit.
 */
const BODY = 'M90 4H98C122 4 138 9 146 22C152 31 154.7 42 154.7 56C154.7 84 153 104 153 128C153 152 156 172 156 195C156 236 130 266 90 266'
  + 'C50 266 24 236 24 195C24 172 27 152 27 128C27 104 25.3 84 25.3 56C25.3 42 28 31 34 22C42 9 58 4 82 4Z';
/** Each part's box (left, top, width, height) and its line. @type {Record<string, { box: [number, number, number, number], d: string }>} */
const SHAPES = {
  MouseLeft: { box: [25, 4, 64, 107], d: 'M78 4.1C58 4 42 9 34 22C28 31 25.3 42 25.3 56C25.3 66.6 25.5 76 25.8 85H37.3Q41.3 85 41.3 89V110.2C54 106.6 70 104.2 89 104V95C89 89 78 90 78 82Z' },
  MouseRight: { box: [91, 4, 64, 109], d: 'M102 4.1C122 4 138 9 146 22C152 31 154.7 42 154.7 56C154.7 78 153.7 95.1 153.2 113C134 107.5 112 104.3 91 104V95C91 89 102 90 102 82Z' },
  MouseMiddle: { box: [80, 36, 20, 44], d: 'M90 36a10 10 0 0 1 10 10V70a10 10 0 0 1-20 0V46a10 10 0 0 1 10-10Z' },
  MouseForward: { box: [23, 89, 16, 35], d: 'M28.4 89H33.4Q38.4 89 38.4 94L39.4 119Q39.4 124 34.4 124H29.4Q24.4 124 24.4 119L23.4 94Q23.4 89 28.4 89Z' },
  MouseBack: { box: [23, 128, 16, 35], d: 'M29.4 128H34.4Q39.4 128 39.4 133L37.8 158Q37.8 163 32.8 163H27.8Q22.8 163 22.8 158L24.4 133Q24.4 128 29.4 128Z' },
};
/**
 * With the wheel's turns, one before the wheel and one behind it: the gap the wheel stands
 * in goes on to the end of the two buttons.
 * @type {typeof SHAPES}
 */
const WITH_TURNS = {
  ...SHAPES,
  MouseLeft: { box: [25, 4, 53, 107], d: 'M78 4.1C58 4 42 9 34 22C28 31 25.3 42 25.3 56C25.3 66.6 25.5 76 25.8 85H37.3Q41.3 85 41.3 89V110.2C52 107 66 104.8 78 104.4Z' },
  MouseRight: { box: [102, 4, 53, 109], d: 'M102 4.1C122 4 138 9 146 22C152 31 154.7 42 154.7 56C154.7 78 153.7 95.1 153.2 113C136 108 118 105 102 104.4Z' },
  WheelUp: { box: [80, 15, 20, 16], d: 'M88 15H92a8 8 0 0 1 0 16H88a8 8 0 0 1 0-16Z' },
  WheelDown: { box: [80, 85, 20, 16], d: 'M88 85H92a8 8 0 0 1 0 16H88a8 8 0 0 1 0-16Z' },
};

/** The order they are drawn in: what lies over another comes after it. */
const DRAWN = ['MouseLeft', 'MouseRight', 'WheelUp', 'MouseMiddle', 'WheelDown', 'MouseForward', 'MouseBack'];

/** The ways the keys of the keyboard move the focus: one step on, one back, to an end. @type {Record<string, -1 | 1 | 'first' | 'last'>} */
const WAYS = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1, Home: 'first', End: 'last' };

/** A part's name. @param {string} id */
function nameOf(id) {
  return { MouseLeft: t('left'), MouseRight: t('right'), WheelUp: t('wheelUp'), WheelDown: t('wheelDown') }[id] ?? keyWord(id);
}

export class CdMousemap extends CdElement {
  static properties = {
    marks: { attribute: false },
    pickable: { attribute: false },
    picked: {},
    label: {},
    disabled: { type: Boolean, reflect: true },
    at: { state: true },
    menu: { state: true },
  };

  constructor() {
    super();
    /** @type {Record<string, MouseMark>} */
    this.marks = {};
    /** The parts that can be picked; null: those hotkeys can have. @type {readonly string[] | null} */
    this.pickable = null;
    /** The part that is picked. */
    this.picked = '';
    this.label = '';
    this.disabled = false;
    /** The part Tab leads to. */
    this.at = '';
    /** The part whose menu is open last. */
    this.menu = '';
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'mouse';
  }

  /** The parts that can be picked, in the arrow keys' order. */
  #picks() {
    const can = this.pickable ?? MOUSE_PICKABLE;
    return MOUSE_PARTS.filter((id) => can.includes(id));
  }

  /** The part Tab leads to: the last one moved to, else the picked one, else the first. */
  #at() {
    const picks = this.#picks();
    return [this.at, this.picked].find((id) => id && picks.includes(/** @type {any} */ (id))) ?? picks[0] ?? '';
  }

  /** @param {string} id @returns {HTMLElement | null} */
  #button(id) {
    return this.querySelector(`button[data-button="${CSS.escape(id)}"]`);
  }

  /** @param {string} id */
  async #pick(id) {
    if (this.disabled) return;
    this.at = id;
    if (this.marks?.[id]?.items) {
      this.menu = id;
      await this.updateComplete;
      /** @type {import('./menu.js').CdMenu} */ (this.querySelector('cd-menu')).toggle(/** @type {HTMLElement} */ (this.#button(id)));
      return;
    }
    this.dispatchEvent(new CustomEvent('button', { detail: { id }, bubbles: true }));
  }

  /** @param {KeyboardEvent} e */
  async #keydown(e) {
    const way = WAYS[e.key];
    const picks = this.#picks();
    if (e.ctrlKey || e.altKey || e.metaKey || !way || !picks.length) return;
    e.preventDefault();
    const at = picks.indexOf(/** @type {any} */ (this.#at()));
    const to = way === 'first' ? 0 : way === 'last' ? picks.length - 1 : Math.min(picks.length - 1, Math.max(0, at + way));
    this.at = picks[to];
    await this.updateComplete;
    this.#button(this.at)?.focus();
  }

  /** @param {FocusOptions} [opts] */
  focus(opts) {
    this.#button(this.#at())?.focus(opts);
  }

  /** @param {string} id @param {string} at @param {typeof SHAPES} shapes */
  #part(id, at, shapes) {
    const { box, d } = shapes[id];
    const place = `--x: ${box[0]}; --y: ${box[1]}; --w: ${box[2]}; --h: ${box[3]}`;
    const mark = this.marks?.[id];
    const tone = mark ? mark.tone || 'marked' : 'plain';
    const color = mark?.color && tone === 'marked' ? String(mark.color) : nothing;
    const name = nameOf(id);
    const label = mark?.text ? t('marked', { button: name, text: mark.text }) : name;
    const turn = TURNS.includes(id);
    const shows = (mark?.count ?? 0) > 1 ? html`<span class="kit-mousemap-mark">${mark?.count}</span>`
      : mark?.icon ? icon(mark.icon) : turn ? html`<span class="kit-mousemap-turn">${icon('chev')}</span>` : nothing;
    const face = html`<svg class="kit-mousemap-shape" viewBox=${box.join(' ')} aria-hidden="true"><path d=${d}></path><path d=${d}></path></svg>${shows}${mark?.corner ? html`<span class="kit-mousemap-corner"></span>` : nothing}`;
    const cls = `kit-mousemap-button ${id}`;
    if (!this.#picks().includes(/** @type {any} */ (id))) {
      // Hotkeys never have the left and right buttons: their tooltip says why.
      const never = !mark && this.pickable == null && (id === 'MouseLeft' || id === 'MouseRight');
      return html`<span class=${`${cls} other`} .style=${place} data-button=${id} data-tone=${tone} data-color=${color} title=${never ? `${name}: ${t('never')}` : label}
        aria-hidden="true">${face}</span>`;
    }
    return html`<button type="button" class=${cls} .style=${place} data-button=${id} data-tone=${tone} data-color=${color} title=${label}
      tabindex=${at === id ? '0' : '-1'} ?disabled=${this.disabled} aria-label=${label} aria-haspopup=${mark?.items ? 'menu' : nothing}
      aria-pressed=${this.picked === id ? 'true' : nothing} @click=${() => this.#pick(id)}>${face}</button>`;
  }

  render() {
    const open = this.marks?.[this.menu];
    const picks = this.#picks();
    const turns = TURNS.some((id) => picks.includes(/** @type {any} */ (id)) || this.marks?.[id]);
    const at = this.#at();
    return html`<div class="kit-mousemap" role="group" aria-label=${this.label || nothing}
        @keydown=${(/** @type {KeyboardEvent} */ e) => this.#keydown(e)}>
        <svg class="kit-mousemap-body" viewBox="0 0 180 270" aria-hidden="true"><path d=${BODY}></path></svg>
        ${DRAWN.filter((id) => turns || !TURNS.includes(id)).map((id) => this.#part(id, at, turns ? WITH_TURNS : SHAPES))}
      </div>
      <cd-menu label=${this.menu ? nameOf(this.menu) : ''} .items=${open?.items ?? []}></cd-menu>`;
  }
}
customElements.define('cd-mousemap', CdMousemap);
