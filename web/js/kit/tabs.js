// @ts-check
// <cd-tabs>: tabs, either links to the views of a page or tabs over one panel.

import { CdElement, icon, setAttr } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { uid } from '../lib/util.js';
import { revealSideways } from './control.js';

/**
 * Whether two lists of tabs look the same: pages give a new list, mostly of the
 * same tabs, every time they draw. (A label that isn't text counts as another.)
 * @param {any[] | undefined} a @param {any[]} b
 */
const sameTabs = (a, b) => a === b || (Array.isArray(a) && a.length === b.length
  && a.every((x, i) => ['value', 'label', 'href', 'disabled', 'sep'].every((k) => x[k] === b[i][k])));

/** The room kept beside the chosen tab in a line that scrolls: some of the next one shows, so there is more. */
const ROOM = 40;

/**
 * Items: `{ value, label, href, disabled, sep }`; `value` is the chosen one.
 * `sep` starts a group: a thin line before the item (Settings and About after
 * what a device does).
 *
 * With `href`s and no `panel` they are the views of a page (Sensors › Readings,
 * Calculated, Alerts): links in a navigation landmark named `label`, the
 * chosen one marked as the current page. Tab moves between them as between any
 * links.
 *
 * With `panel`, the id of the element they show their content in, they are tabs
 * over that panel (WAI-ARIA tabs): Tab reaches the chosen tab, the arrow keys,
 * Home and End choose another, and screen readers read a tab list that controls
 * the panel (which gets the role and name it needs). Without `href`s the page
 * shows the chosen tab's content: `change` tells listeners on the element, and
 * `value` is the choice. With `href`s each tab is a link to its address (a deep
 * link: it opens in a new browser tab too): a click or Enter follows it, and the
 * arrow keys open the tab they reach in place of the address shown, so they
 * leave no trail of addresses behind.
 *
 * `look`: "" for a segmented line; "line" for a line of words, the chosen one
 * underlined, as the page header's tabs (css/shell.css) where the tabs sit in
 * the page itself (a device's tabs).
 *
 * In one line that scrolls sideways when they don't fit, the chosen one kept in
 * view, with a ‹ and a › at its ends while it scrolls, which scroll it (for a
 * mouse: the keyboard brings in the tab it reaches, a finger swipes), dimmed at
 * an end that hides nothing; they stay while it scrolls, so the tabs don't move
 * under the pointer. 44 px targets on a touch screen (css/kit/tabs.css).
 */
export class CdTabs extends CdElement {
  static properties = {
    items: { attribute: false },
    value: {},
    label: {},
    panel: {},
    look: { reflect: true },
  };

  constructor() {
    super();
    /** @type {{ value: string, label: unknown, href?: string, disabled?: boolean, sep?: boolean }[]} */
    this.items = [];
    /** @type {string} */
    this.value = '';
    this.label = '';
    /** The id of the panel the tabs show their content in. */
    this.panel = '';
    /** @type {'' | 'line'} */
    this.look = '';
    this.idBase = uid('tabs');
    /** The line that scrolls, watched for what it hides. @type {Element | null} */
    this.line = null;
    /** @type {ResizeObserver | null} */
    this.sizes = null;
  }

  connectedCallback() {
    super.connectedCallback();
    // Back in the page after a move: its line is watched again (#watch).
    if (this.hasUpdated) this.requestUpdate();
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.sizes?.disconnect();
    this.sizes = null;
    this.line = null;
  }

  /** The id of an item's tab. @param {string} value */
  tabId(value) {
    return `${this.idBase}-${value}`;
  }

  /** @param {string} value */
  #choose(value) {
    if (value === this.value) return;
    this.value = value;
    this.dispatchEvent(new Event('change', { bubbles: true }));
  }

  /** @param {KeyboardEvent} e */
  #key(e) {
    const tabs = /** @type {HTMLElement[]} */ ([...this.querySelectorAll('[role="tab"]:not(:disabled, [aria-disabled="true"])')]);
    const at = tabs.indexOf(/** @type {HTMLElement} */ (e.target));
    if (at < 0) return;
    // Space opens a tab that is a link, as it presses a button.
    if (e.key === ' ' && tabs[at] instanceof HTMLAnchorElement) {
      e.preventDefault();
      tabs[at].click();
      return;
    }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const next = { ArrowRight: at + 1, ArrowDown: at + 1, ArrowLeft: at - 1, ArrowUp: at - 1, Home: 0, End: tabs.length - 1 }[e.key];
    if (next === undefined) return;
    e.preventDefault();
    const tab = tabs[(next + tabs.length) % tabs.length];
    tab.focus();
    if (tab instanceof HTMLAnchorElement) {
      if (tab.dataset.value !== this.value) location.replace(tab.href);
    } else this.#choose(/** @type {string} */ (tab.dataset.value));
  }

  /** Scrolls the line by most of its width, towards `dir` (-1 left, 1 right). @param {number} dir */
  #step(dir) {
    const line = this.line;
    if (!line) return;
    const smooth = !matchMedia('(prefers-reduced-motion: reduce)').matches;
    line.scrollBy({ left: dir * Math.max(80, line.clientWidth * 0.6), behavior: smooth ? 'smooth' : 'auto' });
  }

  /** Brings the chosen tab into view, with some of the next. */
  #reveal() {
    revealSideways(this.line, this.querySelector('.page-tabs :is([aria-current="page"], [aria-selected="true"])'), ROOM);
  }

  /**
   * Shows the ‹ and › while the tabs don't fit the line (without them), marks
   * the line's ends that hide tabs (left, right or both) and dims the ‹ or › at
   * an end that hides nothing.
   */
  #edges() {
    const line = /** @type {HTMLElement | null} */ (this.line);
    if (!line) return;
    const steps = /** @type {HTMLElement[]} */ ([...this.querySelectorAll('.kit-tabs-step')]);
    const room = line.clientWidth + steps.reduce((w, s) => w + (s.hidden ? 0 : s.offsetWidth), 0);
    const scrolls = line.scrollWidth > room + 1;
    const came = scrolls && steps.some((s) => s.hidden);
    for (const step of steps) if (step.hidden === scrolls) step.hidden = !scrolls;
    // They take room from the line: the chosen tab comes back into view.
    if (came) this.#reveal();
    const tabs = line.querySelectorAll('[data-part="tab"]');
    const b = line.getBoundingClientRect();
    const first = tabs[0]?.getBoundingClientRect();
    const last = tabs[tabs.length - 1]?.getBoundingClientRect();
    const sides = [];
    if (scrolls && first && last) {
      if (Math.min(first.left, last.left) < b.left - 1) sides.push('left');
      if (Math.max(first.right, last.right) > b.right + 1) sides.push('right');
    }
    setAttr(line, 'data-more', sides.join(' ') || null);
    for (const step of steps) step.toggleAttribute('data-off', !sides.includes(/** @type {string} */ (step.dataset.step)));
  }

  /**
   * Watches the line (a new one when the tabs turn from links into tabs or
   * back) as it scrolls, and its size and its tabs' (a window, a label, a font
   * that loads), which decide whether they fit.
   * @param {boolean} retabbed  whether the tabs changed
   * @returns {boolean}  Whether the line is a new one.
   */
  #watch(retabbed) {
    const line = this.querySelector('.page-tabs');
    const fresh = line !== this.line;
    this.line = line;
    if (fresh && line) {
      line.addEventListener('scroll', () => this.#edges(), { passive: true, signal: this.life });
      // A tab reached with the keyboard shows whole, with some of the next.
      line.addEventListener('focusin', (e) => revealSideways(line, /** @type {Element} */ (e.target).closest('[data-part="tab"]'), ROOM), { signal: this.life });
    }
    if (!fresh && !retabbed && this.sizes) return false;
    this.sizes ??= new ResizeObserver(() => this.#edges());
    this.sizes.disconnect();
    if (line) {
      this.sizes.observe(line);
      for (const tab of line.querySelectorAll('[data-part="tab"]')) this.sizes.observe(tab);
    }
    return fresh;
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  updated(changed) {
    const retabbed = changed.has('items') && !sameTabs(changed.get('items'), this.items);
    // Measuring has the browser lay out the page at once: only for tabs that changed (their sizes are watched).
    if (this.#watch(retabbed) || retabbed || changed.has('value') || changed.has('look')) {
      this.#edges();
      if (retabbed || changed.has('value')) this.#reveal();
      this.#edges();
    }
    // The panel is the page's element: it gets the role and name tabs need.
    const panel = this.panel ? document.getElementById(this.panel) : null;
    if (!panel) return;
    setAttr(panel, 'role', 'tabpanel');
    setAttr(panel, 'aria-labelledby', this.tabId(this.value));
    if (!panel.hasAttribute('tabindex')) panel.tabIndex = 0;
  }

  /** The ‹ or › at an end of the line: for a pointer (the arrow keys and swiping do the same), so out of the tab list. @param {-1 | 1} dir */
  #stepper(dir) {
    return html`<span class="kit-tabs-step" data-step=${dir < 0 ? 'left' : 'right'} aria-hidden="true" hidden
      @pointerdown=${(/** @type {Event} */ e) => e.preventDefault()} @click=${() => this.#step(dir)}>${icon('chev')}</span>`;
  }

  /** The line of tabs: links of a page's views, or tabs over a panel. */
  #line() {
    const links = this.items.some((i) => i.href);
    if (links && !this.panel) {
      return html`<nav class="seg page-tabs" data-part="tabs" aria-label=${this.label || nothing}>
        ${repeat(this.items, (i) => i.value, (i) => (i.disabled
          ? html`<a data-part="tab" ?data-sep=${!!i.sep} aria-disabled="true">${i.label}</a>`
          : html`<a data-part="tab" ?data-sep=${!!i.sep} href=${i.href} aria-current=${i.value === this.value ? 'page' : nothing}>${i.label}</a>`))}
      </nav>`;
    }
    return html`<div class="seg page-tabs" data-part="tabs" role="tablist" aria-label=${this.label || nothing} @keydown=${(/** @type {KeyboardEvent} */ e) => this.#key(e)}>
      ${repeat(this.items, (i) => i.value, (i) => {
        const on = i.value === this.value;
        if (i.href !== undefined) {
          return html`<a role="tab" data-part="tab" ?data-sep=${!!i.sep} id=${this.tabId(i.value)} data-value=${i.value}
            href=${i.disabled ? nothing : i.href} aria-disabled=${i.disabled ? 'true' : nothing}
            aria-selected=${String(on)} aria-controls=${this.panel || nothing} tabindex=${on ? '0' : '-1'}>${i.label}</a>`;
        }
        return html`<button type="button" role="tab" data-part="tab" ?data-sep=${!!i.sep} id=${this.tabId(i.value)} data-value=${i.value}
          aria-selected=${String(on)} aria-controls=${this.panel || nothing} tabindex=${on ? '0' : '-1'}
          ?disabled=${!!i.disabled} @click=${() => this.#choose(i.value)}>${i.label}</button>`;
      })}
    </div>`;
  }

  render() {
    return html`<div class="kit-tabs">${this.#stepper(-1)}${this.#line()}${this.#stepper(1)}</div>`;
  }
}
customElements.define('cd-tabs', CdTabs);
