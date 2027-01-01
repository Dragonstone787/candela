// @ts-check
// Layout: how a page arranges its components. Pages use these, not their own CSS.
//
// - <cd-page>     the page: its head (title, line under it, actions, then `nav`)
//                 goes in the shell's page header; its children are the body.
// - <cd-section>  a part of a page with a heading.
// - <cd-grid>     columns that fill the width: as many as fit, each at least `min`.
// - <cd-split>    a list beside its detail where there is room, above it where not;
//                 or, narrow, the list or the detail, with a back button.
// - <cd-prose>    paragraphs of text, kept to a readable line length.
// - <cd-toolbar>  controls in a row that wraps: a filter, buttons.
// - <cd-stack>    things one under the other.
// - <cd-form>     labels beside their controls, above them where there is no room.
//
// Each column, pane and card is a size container: the components inside adapt to
// the width they get (container queries), never to the window's.

import { CdElement } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { claimHeader, releaseHeader } from '../shell/header.js';
import './button.js';
import './help.js';
import { messages } from '../lib/i18n.js';

/** The words it says, in one place for translations. */
const t = messages('shell.kit.layout', {
  back: 'Back',
  about: 'About {name}',
});

/**
 * Below this width of its own (px), a split with `showing` shows one pane at a
 * time: what a page gets in a 900 px window with the rail (plan 5.3). Kept
 * with the container queries in css/kit/split.css.
 */
const SPLIT_SINGLE = 768;

/** A heading of the given level (1 to 4). @param {number} level @param {unknown} text @param {string} cls */
function heading(level, text, cls) {
  switch (level) {
    case 1: return html`<h1 class=${cls}>${text}</h1>`;
    case 3: return html`<h3 class=${cls}>${text}</h3>`;
    case 4: return html`<h4 class=${cls}>${text}</h4>`;
    default: return html`<h2 class=${cls}>${text}</h2>`;
  }
}

/**
 * A page. Its children are the page's body; its head is the shell's page header
 * (shell/header.js), at the same place on every page: `heading` is the page's
 * title, `description` a line under it, `actions` (a template) sit at the end
 * of the head, `nav` (a template, such as <cd-tabs>) under it, and `crumbs`
 * ([{ label, href }]) are the pages above this one. The frame around it gives
 * the gutters; a page sets no width of its own (docs/develop/website-kit.md, "Layout").
 */
export class CdPage extends CdElement {
  static properties = {
    heading: {},
    description: {},
    status: { attribute: false },
    actions: { attribute: false },
    nav: { attribute: false },
    crumbs: { attribute: false },
  };

  constructor() {
    super();
    this.heading = '';
    this.description = '';
    /** A badge after the heading (a game's state, the program it lights through). @type {unknown} */
    this.status = null;
    /** @type {unknown} */
    this.actions = null;
    /** @type {unknown} */
    this.nav = null;
    /** @type {{ label: string, href: string }[] | undefined} */
    this.crumbs = undefined;
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    releaseHeader(this);
  }

  updated() {
    claimHeader(this, {
      title: this.heading, status: this.status ?? undefined, description: this.description || undefined, actions: this.actions ?? undefined, tabs: this.nav ?? undefined, crumbs: this.crumbs,
    });
  }

  render() {
    return nothing;
  }
}
customElements.define('cd-page', CdPage);

/**
 * A part of a page: `heading` (level 2 unless `level`), a `description` line,
 * a "?" with `help`, and `actions` (a template) at the end of its head. Its
 * children are its content.
 */
export class CdSection extends CdElement {
  static properties = {
    heading: {},
    description: {},
    help: {},
    level: { type: Number },
    actions: { attribute: false },
  };

  constructor() {
    super();
    this.heading = '';
    this.description = '';
    this.help = '';
    this.level = 2;
    /** @type {unknown} */
    this.actions = null;
  }

  render() {
    if (!this.heading && !this.description && !this.actions) return nothing;
    return html`<div class="kit-section-head">
      <div class="kit-section-text">
        ${this.heading ? html`<div class="kit-section-title">${heading(this.level, this.heading, '')}${this.help
          ? html`<cd-help label=${t('about', { name: this.heading })} .text=${this.help}></cd-help>` : nothing}</div>` : nothing}
        ${this.description ? html`<p class="kit-section-sub">${this.description}</p>` : nothing}
      </div>
      ${this.actions ? html`<div class="kit-section-actions">${this.actions}</div>` : nothing}
    </div>`;
  }
}
customElements.define('cd-section', CdSection);

/**
 * Columns that fill the width: as many as fit, each at least `min` wide (a CSS
 * length, `--col-min` by default) and growing to share what is left (or at most
 * `max`). Each child is a size container, so a card in a narrow column can lay
 * itself out for that width. `gap`: "s", "m" (default) or "l".
 *
 * `pack` packs the children like bricks, so cards of different heights leave no
 * holes; reading order stays along the rows, each child going into the column
 * that is free first. The rows are a pixel high and the grid sets how many each
 * child spans from its height, which it watches: a change inside a card that
 * leaves its height alone costs what it costs in a plain grid. (CSS columns did
 * this before and balanced the whole grid again at every change inside it: four
 * times the layout work at each poll on Sensors.) Don't bind `.style` on the
 * children of a packed grid; it would take their span away.
 */
export class CdGrid extends CdElement {
  static properties = {
    min: {},
    max: {},
    pack: { type: Boolean, reflect: true },
    gap: { reflect: true },
  };

  /** @type {ResizeObserver | null} The children's sizes, while packing. */
  #sizes = null;
  /** @type {MutationObserver | null} Children coming and going, while packing. */
  #kids = null;

  constructor() {
    super();
    this.min = '';
    this.max = '';
    this.pack = false;
    /** @type {'' | 's' | 'm' | 'l'} */
    this.gap = '';
  }

  connectedCallback() {
    super.connectedCallback();
    if (this.pack) this.#watch();
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#unwatch();
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  updated(changed) {
    // Custom properties through the CSSOM, which the content security policy allows.
    if (changed.has('min')) this.min ? this.style.setProperty('--grid-min', this.min) : this.style.removeProperty('--grid-min');
    if (changed.has('max')) this.max ? this.style.setProperty('--grid-max', this.max) : this.style.removeProperty('--grid-max');
    if (changed.has('pack')) this.pack ? this.#watch() : this.#unwatch();
  }

  render() {
    return nothing;
  }

  #watch() {
    if (this.#sizes || !this.isConnected) return;
    const sizes = new ResizeObserver((entries) => this.#span(entries));
    this.#kids = new MutationObserver((records) => {
      for (const r of records) {
        for (const n of r.removedNodes) {
          if (!(n instanceof HTMLElement) || n.parentNode === this) continue;
          sizes.unobserve(n);
          n.style.removeProperty('grid-row-end');
        }
        for (const n of r.addedNodes) if (n instanceof HTMLElement && n.parentNode === this) sizes.observe(n);
      }
    });
    this.#kids.observe(this, { childList: true });
    for (const el of this.children) sizes.observe(el);
    this.#sizes = sizes;
  }

  #unwatch() {
    if (!this.#sizes) return;
    this.#sizes.disconnect();
    this.#kids?.disconnect();
    this.#sizes = this.#kids = null;
    if (!this.pack) for (const el of this.children) /** @type {HTMLElement} */ (el).style.removeProperty('grid-row-end');
  }

  /**
   * Spans as many one-pixel rows as each child is high, and the gap under it.
   * Called between layout and paint, so a child is never shown in the wrong place.
   * @param {ResizeObserverEntry[]} entries
   */
  #span(entries) {
    const gap = parseFloat(getComputedStyle(this).columnGap) || 0;
    for (const e of entries) {
      const el = /** @type {HTMLElement} */ (e.target);
      const high = e.borderBoxSize?.[0]?.blockSize ?? el.offsetHeight;
      if (high) el.style.gridRowEnd = `span ${Math.ceil(high + gap)}`;
      else el.style.removeProperty('grid-row-end');
    }
  }
}
customElements.define('cd-grid', CdGrid);

/**
 * A list and its detail. The first child is the list, the second the detail.
 *
 * Side by side where both fit (the list at least `list` wide, the detail at
 * least `detail`), the list above the detail where not.
 *
 * With `showing` ("list" or "detail"), the page says which one a narrow split
 * shows. Below 768 px of the split's own width (what a page gets in a 900 px
 * window with the rail) only that one shows: the list, or the detail with a
 * back button above it (`back-label`, "Back" by default). From 768 px both
 * show, the list 280 to 340 px wide (at least `list`). The page sets
 * `showing="detail"` when an item opens. The back button sends `back`
 * (cancelable: a page with unsaved work may ask first) and then shows the
 * list. The focus follows: from the list to the back button when the detail
 * opens, and back to the item it came from (or the list's first control) when
 * the list shows again.
 *
 * The split is a size container: it takes the width it is given.
 */
export class CdSplit extends CdElement {
  static properties = {
    list: {},
    detail: {},
    showing: { reflect: true },
    backLabel: { attribute: 'back-label' },
  };

  /** @type {HTMLElement | null} What had the focus in the list when the detail opened. */
  #from = null;
  /** Whether the focus was in what is about to hide. */
  #leaving = false;

  constructor() {
    super();
    this.list = '';
    this.detail = '';
    /** @type {'' | 'list' | 'detail'} */
    this.showing = '';
    this.backLabel = '';
  }

  /** The page's two children: the list and the detail. */
  get panes() {
    const [list = null, detail = null] = [...this.children].filter((c) => !c.classList.contains('kit-split-back'));
    return { list: /** @type {HTMLElement | null} */ (list), detail: /** @type {HTMLElement | null} */ (detail) };
  }

  /** Whether one pane shows at a time now: `showing`, and narrower than 768 px. */
  get single() {
    return !!this.showing && this.getBoundingClientRect().width < SPLIT_SINGLE;
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    // Before a pane hides: whether the focus is in it, and from which item.
    if (!changed.has('showing') || !this.single) return;
    const active = document.activeElement;
    const { list } = this.panes;
    if (this.showing === 'detail') {
      this.#leaving = !!list?.contains(active);
      if (this.#leaving) this.#from = /** @type {HTMLElement} */ (active);
    } else {
      this.#leaving = !list?.contains(active) && (this.contains(active) || active === document.body);
    }
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  updated(changed) {
    if (changed.has('list')) this.list ? this.style.setProperty('--split-list', this.list) : this.style.removeProperty('--split-list');
    if (changed.has('detail')) this.detail ? this.style.setProperty('--split-detail', this.detail) : this.style.removeProperty('--split-detail');
    if (!changed.has('showing') || !this.#leaving) return;
    this.#leaving = false;
    if (this.showing === 'detail') {
      /** @type {HTMLElement | null} */ (this.querySelector(':scope > .kit-split-back cd-button'))?.focus();
      return;
    }
    const back = this.#from?.isConnected ? this.#from
      : /** @type {HTMLElement | null} */ (this.panes.list?.querySelector('button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])') ?? null);
    this.#from = null;
    back?.focus();
  }

  #back() {
    if (!this.dispatchEvent(new Event('back', { cancelable: true }))) return;
    this.showing = 'list';
  }

  render() {
    return html`<div class="kit-split-back"><cd-button ghost icon="chev" label=${this.backLabel || t('back')}
      @click=${() => this.#back()}></cd-button></div>`;
  }
}
customElements.define('cd-split', CdSplit);

/** Paragraphs and lists of text, each line no longer than is easy to read. */
export class CdProse extends CdElement {
  render() {
    return nothing;
  }
}
customElements.define('cd-prose', CdProse);

/**
 * Controls in a row that wraps. A child marked `grow` takes the room that is
 * left (a filter field); a child marked `end` and those after it go to the end.
 * `text` is a line in front of them (what the row is), `note` a quieter one at
 * the end (a count, when it was updated).
 */
export class CdToolbar extends CdElement {
  static properties = {
    text: {},
    note: {},
  };

  constructor() {
    super();
    this.text = '';
    this.note = '';
  }

  render() {
    return html`${this.text ? html`<p class="kit-toolbar-text">${this.text}</p>` : nothing}${this.note
      ? html`<p class="kit-toolbar-note">${this.note}</p>` : nothing}`;
  }
}

/** Things one under the other: fields, check boxes. `gap`: "s", "m" (default) or "l". */
export class CdStack extends CdElement {
  static properties = {
    gap: { reflect: true },
  };

  constructor() {
    super();
    /** @type {'' | 's' | 'm' | 'l'} */
    this.gap = '';
  }

  render() {
    return nothing;
  }
}
customElements.define('cd-stack', CdStack);
customElements.define('cd-toolbar', CdToolbar);

/**
 * A form: each control with `layout="row"` is a row, its label in the first
 * column and the control with its help in the second; on a narrow form the
 * label goes above. <cd-form-row> holds a control that is no kit control.
 */
export class CdForm extends CdElement {
  render() {
    return nothing;
  }
}
customElements.define('cd-form', CdForm);
