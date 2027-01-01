// @ts-check
// <cd-pattern-tools>: the row under the drawing. On the left the tools (pen, eraser,
// fill, shapes) and the pattern's colours: a click chooses one, a second click on the
// chosen one or + opens the colour picker. On the right what changes the whole frame:
// push it round, mirror it left to right or top to bottom, clear it.
//
//   <cd-pattern-tools .colours=${track.colors} .colour=${1} tool="pen" .stamp=${'heart'}
//     @tool=${…} @colour=${…} @colours=${…} @stamp=${…} @frame-change=${…}></cd-pattern-tools>
//
// Events (bubbling): `tool` { tool }, `colour` { n } (1 to 8), `colours` { colours,
// removed, done } (`removed`: the number of the colour taken away, whose cells go
// empty), `stamp` { shape, name } (a shape to put down), `frame-change` { op: 'shift',
// dc, dr } | { op: 'mirror', axis } | { op: 'clear' }.

import { CdElement } from '../../base/element.js';
import { html, nothing } from '../../base/lit.js';
import { LIMITS } from '../../lib/animations.js';
import { messages } from '../../lib/i18n.js';
import './pattern-shapes.js';
import '../../kit/button.js';
import '../../kit/popover.js';
import '../../kit/colour.js';

const t = messages('lighting.animation.pattern.tools', {
  tools: 'Drawing tools',
  pen: 'Pen',
  eraser: 'Eraser',
  fill: 'Fill',
  shapes: 'Shapes',
  colours: 'Colours',
  colour: 'Colour {n}',
  change: 'Change colour {n}',
  add: 'Add a colour',
  remove: 'Remove',
  move: 'Move the picture',
  left: 'Left',
  right: 'Right',
  up: 'Up',
  down: 'Down',
  mirrorX: 'Mirror left to right',
  mirrorY: 'Mirror top to bottom',
  clear: 'Clear the frame',
});

/** Colours added with +, the first the pattern doesn't have yet. */
const MORE = ['#ff2a6d', '#ffae00', '#fff3e0', '#7a1238', '#2b7bff', '#1fd18a', '#a040ff', '#ffffff'];

export class CdPatternTools extends CdElement {
  static properties = {
    colours: { attribute: false },
    colour: { type: Number },
    tool: {},
    stamp: {},
    _editing: { state: true },
  };

  constructor() {
    super();
    /** @type {string[]} */
    this.colours = ['#ffffff'];
    this.colour = 1;
    this.tool = 'pen';
    /** The name of the shape on the pointer, or ''. */
    this.stamp = '';
    /** The colour in the picker, from 1. */
    this._editing = 0;
  }

  /** @param {string} type @param {any} detail */
  tell(type, detail) { this.dispatchEvent(new CustomEvent(type, { bubbles: true, detail })); }

  get pop() { return /** @type {import('../../kit/popover.js').CdPopover | null} */ (this.querySelector('.pat-colour-pop')); }

  /** A click on colour `n`: chosen, or its picker when it already was. @param {number} n @param {HTMLElement} at */
  clickColour(n, at) {
    if (n === this.colour && this.tool !== 'eraser') { this._editing = n; this.pop?.show(at); return; }
    this.tell('colour', { n });
  }

  /** @param {HTMLElement} at */
  addColour(at) {
    if (this.colours.length >= LIMITS.colors) return;
    const next = MORE.find((c) => !this.colours.includes(c)) ?? '#ffffff';
    const n = this.colours.length + 1;
    this.tell('colours', { colours: [...this.colours, next], removed: 0, done: true });
    this.tell('colour', { n });
    this._editing = n;
    // The new swatch is drawn first, then the picker opens under it.
    this.updateComplete.then(() => this.pop?.show(/** @type {HTMLElement} */ (this.querySelector(`[data-colour="${n}"]`) ?? at)));
  }

  /** @param {Event} e @param {boolean} done */
  picked(e, done) {
    e.stopPropagation();
    const n = this._editing, hex = /** @type {any} */ (e.target).value;
    if (!n || typeof hex !== 'string' || !/^#[0-9a-f]{6}$/i.test(hex)) return;
    this.tell('colours', { colours: this.colours.map((c, i) => (i === n - 1 ? hex : c)), removed: 0, done });
  }

  removeColour() {
    const n = this._editing;
    this.pop?.hide();
    if (!n || this.colours.length <= 1) return;
    this.tell('colours', { colours: this.colours.filter((_, i) => i !== n - 1), removed: n, done: true });
    if (this.colour >= n) this.tell('colour', { n: Math.max(1, this.colour - 1) });
  }

  picker() {
    const n = this._editing, hex = this.colours[n - 1];
    if (!hex) return nothing;
    return html`<cd-colour-picker .value=${hex} label=${t('colour', { n })}
        @input=${(/** @type {Event} */ e) => this.picked(e, false)} @change=${(/** @type {Event} */ e) => this.picked(e, true)}></cd-colour-picker>
      ${this.colours.length > 1 ? html`<div class="pat-colour-foot"><cd-button small ghost danger icon="trash" label=${t('remove')} data-role="remove-colour"
        @click=${() => this.removeColour()}></cd-button></div>` : nothing}`;
  }

  /** @param {'pen' | 'eraser' | 'fill'} tool @param {string} icon */
  toolButton(tool, icon) {
    return html`<cd-button icon-only small icon=${icon} label=${t(/** @type {any} */ (tool))} data-tool=${tool} .pressed=${this.tool === tool && !this.stamp}
      @click=${() => this.tell('tool', { tool })}></cd-button>`;
  }

  /** @param {number} dc @param {number} dr @param {string} icon @param {string} name @param {string} cls */
  arrow(dc, dr, icon, name, cls) {
    return html`<cd-button icon-only small class=${cls} icon=${icon} label=${t(/** @type {any} */ (name))} data-move=${name}
      @click=${() => this.tell('frame-change', { op: 'shift', dc, dr })}></cd-button>`;
  }

  render() {
    const choosing = this.tool !== 'eraser';
    return html`<div class="pat-tools" role="toolbar" aria-label=${t('tools')}>
      ${this.toolButton('pen', 'edit')}
      ${this.toolButton('eraser', 'eraser')}
      ${this.toolButton('fill', 'fill')}
      <cd-popover class="pat-shapes-pop" label=${t('shapes')} .content=${() => html`<cd-pattern-shapes
          @pick=${(/** @type {any} */ e) => { e.stopPropagation(); this.tell('stamp', e.detail); /** @type {any} */ (this.querySelector('.pat-shapes-pop'))?.hide(); }}></cd-pattern-shapes>`}>
        <cd-button icon-only small icon="shapes" label=${t('shapes')} data-tool="shapes" .pressed=${!!this.stamp}></cd-button>
      </cd-popover>
      <span class="pat-tools-gap" aria-hidden="true"></span>
      <div class="pat-colours" role="radiogroup" aria-label=${t('colours')}>
        ${this.colours.map((hex, i) => {
          const n = i + 1, on = choosing && n === this.colour;
          return html`<button type="button" role="radio" class=${`pat-colour${on ? ' is-on' : ''}`} data-colour=${n} aria-checked=${String(on)}
            title=${on ? t('change', { n }) : t('colour', { n })} aria-label=${t('colour', { n })} tabindex=${on || (!choosing && n === 1) ? '0' : '-1'}
            .style=${`--swatch:${hex}`} @click=${(/** @type {Event} */ e) => this.clickColour(n, /** @type {HTMLElement} */ (e.currentTarget))}
            @keydown=${(/** @type {KeyboardEvent} */ e) => this.colourKey(e, n)}></button>`;
        })}
        ${this.colours.length < LIMITS.colors ? html`<cd-button icon-only small ghost icon="plus" label=${t('add')} data-role="add-colour"
          @click=${(/** @type {Event} */ e) => this.addColour(/** @type {HTMLElement} */ (e.currentTarget))}></cd-button>` : nothing}
      </div>
      <cd-popover class="pat-colour-pop" label=${t('colours')} .content=${() => this.picker()}
        @close=${(/** @type {any} */ e) => { if (!e.currentTarget.open) this._editing = 0; }}></cd-popover>
      <span class="pat-tools-end" aria-hidden="true"></span>
      <cd-popover class="pat-move-pop" label=${t('move')} placement="bottom-end" .content=${() => html`<div class="pat-move">
          ${this.arrow(0, -1, 'up', 'up', 'pat-move-up')}${this.arrow(-1, 0, 'chev', 'left', 'pat-move-left')}
          ${this.arrow(1, 0, 'chev', 'right', 'pat-move-right')}${this.arrow(0, 1, 'down', 'down', 'pat-move-down')}
        </div>`}>
        <cd-button icon-only small icon="move" label=${t('move')} data-role="move"></cd-button>
      </cd-popover>
      <cd-button icon-only small icon="mirror" label=${t('mirrorX')} data-role="mirror-x" @click=${() => this.tell('frame-change', { op: 'mirror', axis: 'x' })}></cd-button>
      <cd-button icon-only small icon="flip" label=${t('mirrorY')} data-role="mirror-y" @click=${() => this.tell('frame-change', { op: 'mirror', axis: 'y' })}></cd-button>
      <cd-button icon-only small icon="trash" label=${t('clear')} data-role="clear" @click=${() => this.tell('frame-change', { op: 'clear' })}></cd-button>
    </div>`;
  }

  /** The arrow keys move along the colours and choose, as in a group of radio buttons. @param {KeyboardEvent} e @param {number} n */
  colourKey(e, n) {
    const by = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 0;
    if (!by) return;
    e.preventDefault();
    const next = ((n - 1 + by + this.colours.length) % this.colours.length) + 1;
    this.tell('colour', { n: next });
    this.updateComplete.then(() => /** @type {HTMLElement | null} */ (this.querySelector(`[data-colour="${next}"]`))?.focus());
  }
}
customElements.define('cd-pattern-tools', CdPatternTools);
