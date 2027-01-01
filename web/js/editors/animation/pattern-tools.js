// @ts-check
// <cd-pattern-tools>: the row under the drawing. On the left the tools (pen, eraser,
// fill, shapes) and the pattern's colours (pattern-colours.js). On the right what changes
// the whole frame: push it round, mirror it left to right or top to bottom, clear it.
//
//   <cd-pattern-tools .colours=${track.colors} .colour=${1} tool="pen" .stamp=${'heart'}
//     @tool=${…} @colour=${…} @colours=${…} @stamp=${…} @frame-change=${…}></cd-pattern-tools>
//
// Events (bubbling): `tool` { tool }, `colour` and `colours` of the row of colours,
// `stamp` { shape, name } (a shape to put down), `frame-change` { op: 'shift', dc, dr } |
// { op: 'mirror', axis } | { op: 'clear' }.

import { CdElement } from '../../base/element.js';
import { html } from '../../base/lit.js';
import { messages } from '../../lib/i18n.js';
import './pattern-colours.js';
import './pattern-shapes.js';
import '../../kit/button.js';
import '../../kit/popover.js';

const t = messages('lighting.animation.pattern.tools', {
  tools: 'Drawing tools',
  pen: 'Pen',
  eraser: 'Eraser',
  fill: 'Fill',
  shapes: 'Shapes',
  move: 'Move the picture',
  left: 'Left',
  right: 'Right',
  up: 'Up',
  down: 'Down',
  mirrorX: 'Mirror left to right',
  mirrorY: 'Mirror top to bottom',
  clear: 'Clear the frame',
});

export class CdPatternTools extends CdElement {
  static properties = {
    colours: { attribute: false },
    colour: { type: Number },
    tool: {},
    stamp: {},
  };

  constructor() {
    super();
    /** @type {string[]} */
    this.colours = ['#ffffff'];
    this.colour = 1;
    this.tool = 'pen';
    /** The name of the shape on the pointer, or ''. */
    this.stamp = '';
  }

  /** @param {string} type @param {any} detail */
  tell(type, detail) { this.dispatchEvent(new CustomEvent(type, { bubbles: true, detail })); }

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
    return html`<div class="pat-tools" role="toolbar" aria-label=${t('tools')}>
      ${this.toolButton('pen', 'edit')}
      ${this.toolButton('eraser', 'eraser')}
      ${this.toolButton('fill', 'fill')}
      <cd-popover class="pat-shapes-pop" label=${t('shapes')} .content=${() => html`<cd-pattern-shapes
          @pick=${(/** @type {any} */ e) => { e.stopPropagation(); this.tell('stamp', e.detail); /** @type {any} */ (this.querySelector('.pat-shapes-pop'))?.hide(); }}></cd-pattern-shapes>`}>
        <cd-button icon-only small icon="shapes" label=${t('shapes')} data-tool="shapes" .pressed=${!!this.stamp}></cd-button>
      </cd-popover>
      <span class="pat-tools-gap" aria-hidden="true"></span>
      <cd-pattern-colours .colours=${this.colours} .colour=${this.colour} ?off=${this.tool === 'eraser'}></cd-pattern-colours>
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

}
customElements.define('cd-pattern-tools', CdPatternTools);
