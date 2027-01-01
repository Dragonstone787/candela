// @ts-check
// <cd-menu>: a list of actions that opens from a button ("⋯", "Add a card").
//
//   <cd-menu label="More for the CPU" placement="bottom-end" .items=${[
//     { label: 'Rename', icon: 'edit', run: () => rename() },
//     { label: 'Pinned', checked: true, run: () => togglePin() },
//     { separator: true },
//     { label: 'Remove', icon: 'trash', danger: true, run: () => remove() },
//   ]}><cd-button icon-only icon="more" label="More for the CPU"></cd-button></cd-menu>
//
// API
// - The child is the button that opens it (as in <cd-popover>, popover.js, which
//   this extends: placement, open, show(), hide(), `open` and `close` events).
// - `items`: `{ label, value?, icon?, dot?, detail?, disabled?, danger?, checked?, radio?,
//   href?, run? }`; `{ group: 'Sort by' }` starts a named group, `{ separator: true }`
//   draws a line. `checked` (true or false) makes an item a check box, with
//   `radio` one of a group of choices. `href` makes it a link. `dot` ('ok',
//   'warn', 'bad', 'off') puts a state's dot before the label; `detail` says
//   the state in words.
// - Choosing an item closes the menu, gives the focus back to the button, runs
//   `run` and sends `select` (not bubbling) with `detail: { value, item }`.
// - `label` names the menu; without one, the button names it. `inline` shows it
//   open in the page (the kit page's samples).
//
// Keys (the WAI-ARIA menu button pattern): Enter, Space or Down on the button open
// it on the first item, Up on the last; Up, Down, Home and End move; a letter
// moves to the next item that starts with it; Enter or Space chooses; Escape
// closes; Tab closes and moves on from the button. Disabled items can be reached
// (so screen readers find them) but not chosen.
//
// The context menu (docs/develop/website-frame.md, "Context menus"): a right click on a thing (a
// row, a tile, a card) shows that thing's actions at the pointer, the same ones
// as its "⋯" menu. The thing declares them once, and both show them:
//
//   const menu = { name: fan.name, items: () => [
//     { label: 'Rename', icon: 'edit', run: () => rename(fan) },
//     { separator: true },
//     { label: 'Remove', icon: 'trash', danger: true, run: () => remove(fan) },
//   ] };
//   html`<div class="row" ${actions(menu)}>…
//     <cd-menu label=${`More for ${fan.name}`} .items=${menuItems(menu)}>…</cd-menu></div>`
//
// - `actions(spec)` (an element directive) or setActions(el, spec) (for
//   elements made without Lit) gives an element its actions: `name` names the
//   menu ("Menu for Port 1"); `items` are <cd-menu>'s, or a function that
//   gives them, called when the menu opens. No items: the element has none.
// - copyName(text) and copyValue(text) are items that copy a name or a reading.
// - Shift+F10 and the Menu key open the menu of the focused element's thing,
//   at that element; the focus goes back to it when the menu closes.
// - The browser keeps its own menu in text fields, on selected text, on links
//   in the text, and whenever Shift is held. Elsewhere a right click shows the
//   thing's menu, or nothing (the chrome and empty areas). A page that handles
//   `contextmenu` itself calls preventDefault().

import { CdPopover, controlOf } from './popover.js';
import { Directive, directive, html, noChange, nothing, PartType } from '../base/lit.js';
import { icon } from '../base/element.js';
import { uid } from '../lib/util.js';
import { placeAtPoint, placeBox } from '../lib/place.js';
import { messages } from '../lib/i18n.js';
import { toast } from './toast.js';

const tr = messages('shell.kit.menu', {
  // The context menu's name, after the thing it is for.
  menuFor: 'Menu for {name}',
  copyName: 'Copy name',
  copyValue: 'Copy value',
  copied: 'Copied',
  notCopied: 'Couldn’t copy: the browser didn’t allow it.',
});

/**
 * A thing's actions: the menu's name (the thing's) and its items. Functions
 * are called as the menu opens, with what was right-clicked inside the thing.
 * @typedef {{ name: string | ((target?: Element) => string),
 *   items: MenuItem[] | ((target?: Element) => MenuItem[]) }} Actions
 */
/**
 * @typedef {{ label: string, value?: string, icon?: string, dot?: 'ok' | 'warn' | 'bad' | 'off', detail?: string, disabled?: boolean, danger?: boolean,
 *   checked?: boolean, radio?: boolean, href?: string, run?: () => void }} MenuAction
 * @typedef {MenuAction | { group: string } | { separator: true }} MenuItem
 */

export class CdMenu extends CdPopover {
  /** @type {import('../base/lit.js').PropertyDeclarations} */
  static properties = {
    items: { attribute: false },
  };

  static panelRole = 'menu';
  static part = 'menu';

  /** Open on the last item (Up on the button). */
  #fromEnd = false;

  constructor() {
    super();
    /** @type {MenuItem[]} */
    this.items = [];
  }

  get popupKind() {
    return 'menu';
  }

  /** The items the arrow keys move through. @returns {HTMLElement[]} */
  get #entries() {
    const panel = this.panel;
    return panel ? [.../** @type {NodeListOf<HTMLElement>} */ (panel.querySelectorAll('.kit-menu-item'))] : [];
  }

  /** @param {HTMLElement} panel */
  focusIn(panel) {
    // Without a label of its own, the button names the menu.
    const control = this.trigger ? controlOf(this.trigger) : null;
    if (!this.label && control) {
      if (!control.id) control.id = uid('menubtn');
      panel.setAttribute('aria-labelledby', control.id);
    } else panel.removeAttribute('aria-labelledby');
    const all = this.#entries;
    ((this.#fromEnd ? all.at(-1) : all[0]) ?? panel).focus({ preventScroll: true });
    this.#fromEnd = false;
  }

  /** @param {KeyboardEvent} e */
  triggerKey(e) {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    this.#fromEnd = e.key === 'ArrowUp';
    if (this.shown) this.focusIn(/** @type {HTMLElement} */ (this.panel));
    else this.show(/** @type {Element} */ (e.currentTarget));
  }

  /** @param {KeyboardEvent} e */
  panelKey(e) {
    const all = this.#entries;
    const at = all.indexOf(/** @type {HTMLElement} */ (document.activeElement));
    /** @param {number} i */
    const go = (i) => { e.preventDefault(); all[(i + all.length) % all.length]?.focus(); };
    switch (e.key) {
      case 'ArrowDown': go(at + 1); return;
      case 'ArrowUp': go(at < 0 ? -1 : at - 1); return;
      case 'Home': go(0); return;
      case 'End': go(-1); return;
      case 'Tab': {
        // Closes, and Tab goes on from the button (the focus moves before the browser's own step).
        if (this.trigger) controlOf(this.trigger).focus({ preventScroll: true });
        this.hide();
        return;
      }
      default:
    }
    if (e.key.length === 1 && e.key !== ' ' && !e.ctrlKey && !e.metaKey && !e.altKey) {
      // Type to move: the next item that starts with the letter.
      const k = e.key.toLowerCase();
      const order = [...all.slice(at + 1), ...all.slice(0, at + 1)];
      const hit = order.find((el) => el.textContent?.trim().toLowerCase().startsWith(k));
      if (hit) {
        e.preventDefault();
        hit.focus();
      }
    }
  }

  /** @param {MenuAction} item @param {Event} e */
  #choose(item, e) {
    if (item.disabled) {
      e.preventDefault();
      return;
    }
    // The focus goes back to the button first, so a dialog the action opens
    // returns it there when it closes.
    if (this.trigger && !this.inline) controlOf(this.trigger).focus({ preventScroll: true });
    this.hide();
    item.run?.();
    this.dispatchEvent(new CustomEvent('select', { detail: { value: item.value ?? item.label, item } }));
  }

  /** @param {MenuAction} item */
  #item(item) {
    const checkable = typeof item.checked === 'boolean';
    const role = checkable ? (item.radio ? 'menuitemradio' : 'menuitemcheckbox') : 'menuitem';
    const cls = item.danger ? 'kit-menu-item danger' : 'kit-menu-item';
    const body = html`${checkable ? html`<span class="kit-menu-mark">${item.checked ? icon('check') : nothing}</span>` : nothing}${item.icon ? icon(item.icon) : nothing}${item.dot
      ? html`<span class="kit-menu-dot" data-tone=${item.dot} aria-hidden="true"></span>` : nothing}<span class="kit-menu-text"><span>${item.label}</span>${item.detail
      ? html`<span class="kit-menu-detail">${item.detail}</span>` : nothing}</span>`;
    if (item.href && !item.disabled) {
      return html`<a class=${cls} role=${role} tabindex="-1" href=${item.href} aria-checked=${checkable ? String(!!item.checked) : nothing} @click=${(/** @type {Event} */ e) => this.#choose(item, e)}>${body}</a>`;
    }
    return html`<button type="button" class=${cls} role=${role} tabindex="-1"
      aria-checked=${checkable ? String(!!item.checked) : nothing} aria-disabled=${item.disabled ? 'true' : nothing}
      @click=${(/** @type {Event} */ e) => this.#choose(item, e)}>${body}</button>`;
  }

  panelContent() {
    /** @type {{ heading: string, items: MenuAction[] }[]} */
    const sections = [{ heading: '', items: [] }];
    /** @type {unknown[]} */
    const out = [];
    const flush = () => {
      const s = sections.pop();
      if (!s || (!s.items.length && !s.heading)) return;
      if (!s.heading) {
        out.push(s.items.map((i) => this.#item(i)));
        return;
      }
      const id = uid('menug');
      out.push(html`<div role="group" aria-labelledby=${id}><div class="kit-menu-group" id=${id}>${s.heading}</div>${s.items.map((i) => this.#item(i))}</div>`);
    };
    for (const it of this.items) {
      if ('separator' in it) {
        flush();
        out.push(html`<div class="kit-menu-sep" role="separator"></div>`);
        sections.push({ heading: '', items: [] });
      } else if ('group' in it) {
        flush();
        sections.push({ heading: it.group, items: [] });
      } else sections.at(-1)?.items.push(it);
    }
    flush();
    return out;
  }
}
customElements.define('cd-menu', CdMenu);

/* ─── The context menu ─── */

/** The elements that have actions. @type {WeakMap<Element, Actions>} */
const owners = new WeakMap();

/**
 * Gives `el` its actions (`spec`), or takes them away (null). It is marked
 * `data-actions` for the tests and themes.
 * @param {Element} el @param {Actions | null | undefined} spec
 */
export function setActions(el, spec) {
  if (spec) owners.set(el, spec);
  else owners.delete(el);
  el.toggleAttribute('data-actions', !!spec);
}

/** The actions of `el`, if it has any. @param {Element} el */
export const actionsOf = (el) => owners.get(el) ?? null;

/**
 * A thing's items now; `target` is what was right-clicked (or has the focus)
 * inside it, for a thing that stands for many (a table, by its rows).
 * @param {Actions} spec @param {Element} [target] @returns {MenuItem[]}
 */
export const menuItems = (spec, target) => (typeof spec.items === 'function' ? spec.items(target) : spec.items) ?? [];

/** A thing's name, for its menu. @param {Actions} spec @param {Element} [target] */
const nameOf = (spec, target) => (typeof spec.name === 'function' ? spec.name(target) : spec.name);

class ActionsDirective extends Directive {
  /** @param {import('../base/lit.js').PartInfo} part */
  constructor(part) {
    super(part);
    if (part.type !== PartType.ELEMENT) throw new Error('actions() goes on an element: <div ${actions(spec)}>');
  }

  /** @param {Actions | null | undefined} spec */
  render(spec) { return noChange; }

  /** @param {import('../base/lit.js').ElementPart} part @param {[Actions | null | undefined]} args */
  update(part, [spec]) {
    setActions(part.element, spec);
    return noChange;
  }
}

/** An element directive that gives the element its actions (setActions). */
export const actions = directive(ActionsDirective);

/** Copies `text`, and says so. @param {string} text */
async function copy(text) {
  let ok;
  try {
    await navigator.clipboard.writeText(text);
    ok = true;
  } catch {
    // Without the Clipboard API (not a secure context): a selected field, copied.
    const field = document.createElement('textarea');
    field.value = text;
    field.setAttribute('readonly', '');
    field.style.position = 'fixed';
    field.style.opacity = '0';
    document.body.append(field);
    field.select();
    try { ok = document.execCommand('copy'); } catch { ok = false; }
    field.remove();
  }
  toast(ok ? tr('copied') : tr('notCopied'), { kind: ok ? 'ok' : 'warn' });
}

/** An item that copies a name. @param {string} text @returns {MenuAction} */
export const copyName = (text) => ({ label: tr('copyName'), icon: 'copy', run: () => { copy(text); } });

/** An item that copies a reading (its value and unit, as shown). @param {string} text @returns {MenuAction} */
export const copyValue = (text) => ({ label: tr('copyValue'), icon: 'copy', run: () => { copy(text); } });

/** Whether `el` takes text, where the browser's menu (cut, copy, paste, spelling) is the one. @param {Element} el */
export const isTextField = (el) => (el instanceof HTMLElement && el.isContentEditable)
  || el.matches('textarea, input:not([type="checkbox"], [type="radio"], [type="range"], [type="button"], [type="submit"], [type="reset"], [type="color"], [type="file"], [type="image"])');

/** A link in the text (not one drawn as a button, a tab or an item): the browser's menu opens it elsewhere or copies it. @param {Element} el */
const isTextLink = (el) => el.matches('a[href]:not([role], .kit-btn, .btn, .icon-btn)') && !el.closest('cd-button');

/**
 * What a right click at `target` opens: the actions of the nearest thing
 * around it; 'browser' where the browser's own menu stays (a text field, or a
 * link with no thing around it); or null (nothing: the app's chrome, an empty
 * area, an open menu). A link inside a thing (its name, a row that is a link)
 * gives the thing's menu, which has Open where the thing opens.
 * @param {Element | null} target
 * @returns {{ el: Element, spec: Actions, items: MenuItem[], target: Element } | 'browser' | null}
 */
export function actionsAt(target) {
  let link = false;
  for (let el = target; el; el = el.parentElement) {
    if (isTextField(el)) return 'browser';
    if (el.matches('.kit-pop-menu')) return null;
    const spec = owners.get(el);
    if (spec) {
      const items = menuItems(spec, target ?? el);
      if (items.some((i) => 'label' in i)) return { el, spec, items, target: target ?? el };
    }
    link ||= isTextLink(el);
  }
  return link ? 'browser' : null;
}

/** Whether the point is on selected text (the browser's menu copies it). @param {number} x @param {number} y */
function onSelection(x, y) {
  const sel = document.getSelection();
  if (!sel || sel.isCollapsed || !sel.rangeCount) return false;
  for (let i = 0; i < sel.rangeCount; i++) {
    for (const r of sel.getRangeAt(i).getClientRects()) {
      if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) return true;
    }
  }
  return false;
}

/**
 * <cd-context-menu>: the one context menu, a <cd-menu> without a button, opened
 * at a point or at an element (openFor). It closes as a menu does, and also when
 * the page scrolls, the window changes size or loses the focus; the focus goes
 * back where it was.
 */
export class CdContextMenu extends CdMenu {
  /** The point it opened at; null: at the element the span covers. @type {{ x: number, y: number } | null} */
  #point = null;
  /** What had the focus before it opened. @type {HTMLElement | null} */
  #returnTo = null;
  /** The closing listeners while open. @type {AbortController | null} */
  #watch = null;
  /** The thing whose menu it is. @type {Element | null} */
  #thing = null;
  /** The element it opened at (the keyboard's focus), when not at a point. @type {Element | null} */
  #atEl = null;

  constructor() {
    super();
    this.addEventListener('open', () => this.#watchClose());
    this.addEventListener('close', () => {
      this.#watch?.abort();
      this.#watch = null;
      const now = document.activeElement;
      if (!now || now === document.body || this.panel?.contains(now)) this.#giveBack();
    });
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'context-menu';
  }

  /** Closing: its closing listeners end now (an action may open a dialog that Escape must reach). */
  hide() {
    this.#watch?.abort();
    this.#watch = null;
    super.hide();
  }

  /** No button opens it. */
  get trigger() { return null; }

  /** What it opens from, for <cd-popover> (it is placed by place()). @returns {HTMLElement | null} */
  get #at() { return this.querySelector(':scope > .kit-ctx-at'); }

  render() {
    return html`<span class="kit-ctx-at" aria-hidden="true"></span>${super.render()}`;
  }

  /**
   * Opens with `items`, named after the thing, at the pointer's `point` or at
   * the element `at` (the keyboard's focus).
   * @param {{ el: Element, spec: Actions, items: MenuItem[], target?: Element }} hit
   * @param {{ point?: { x: number, y: number }, at?: Element }} where
   */
  async openFor({ el, spec, items, target }, { point, at }) {
    this.#thing = el;
    const before = document.activeElement;
    if (!(before instanceof HTMLElement) || !this.contains(before)) this.#returnTo = before instanceof HTMLElement && before !== document.body ? before : null;
    this.label = tr('menuFor', { name: nameOf(spec, target) });
    this.items = items.map((i) => ('run' in i && i.run ? { ...i, run: () => { this.#giveBack(); i.run?.(); } } : i));
    this.#point = point ?? null;
    await this.updateComplete;
    this.#atEl = at ?? null;
    const span = this.#at;
    if (!span) return;
    if (this.shown) {
      // Still showing (a right click elsewhere began to close it): it moves there.
      this.open = true;
      await this.updateComplete;
      this.#watchClose();
      this.place();
      this.focusIn(/** @type {HTMLElement} */ (this.panel));
    } else this.show(span);
  }

  /**
   * A manual popover: the browser's light dismiss would close it on the button's
   * release where the menu opens as it is pressed (Linux, a long press); a press
   * outside and Escape close it instead (#watchClose).
   * @param {import('../base/lit.js').PropertyValues<this>} changed
   */
  updated(changed) {
    const panel = this.panel;
    if (panel && panel.getAttribute('popover') !== 'manual') panel.setAttribute('popover', 'manual');
    super.updated(changed);
  }

  /** At the point: right of and below it, as the system's menus open; at an element: under it. */
  place() {
    const panel = this.panel;
    if (!panel || !this.shown) return;
    const root = document.documentElement;
    const view = { width: root.clientWidth, height: root.clientHeight };
    panel.style.setProperty('--pop-max-h', 'none');
    const box = { width: panel.offsetWidth, height: panel.offsetHeight };
    const at = this.#point ? placeAtPoint(this.#point, box, view)
      : placeBox((this.#atEl ?? this).getBoundingClientRect(), box, view, { placement: 'bottom-start' });
    panel.style.setProperty('--pop-max-h', `${at.maxHeight}px`);
    panel.style.left = `${at.left}px`;
    panel.style.top = `${at.top}px`;
    panel.dataset.placement = at.placement;
  }

  /** The focus back where it was (before an action runs, so a dialog it opens gives it back there). */
  #giveBack() {
    const back = this.#returnTo;
    if (back?.isConnected) back.focus({ preventScroll: true });
  }

  /**
   * While open: Escape, a press outside it, a scroll outside it, a change of
   * the window's size, or the window losing the focus closes it.
   */
  #watchClose() {
    this.#watch?.abort();
    const watch = new AbortController();
    this.#watch = watch;
    const { signal } = watch;
    const close = () => this.hide();
    const outside = (/** @type {Event} */ e) => !(e.target instanceof Node && this.panel?.contains(e.target));
    document.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape') return;
      e.preventDefault();
      e.stopPropagation();
      if (this.panel?.contains(document.activeElement)) this.#giveBack();
      close();
    }, { capture: true, signal });
    document.addEventListener('pointerdown', (e) => { if (outside(e)) close(); }, { capture: true, signal });
    window.addEventListener('resize', close, { signal });
    window.addEventListener('blur', close, { signal });
    // A scroll that moves the thing (a scroll event can come late, for a scroll before it opened).
    const thing = this.#thing;
    const was = thing?.getBoundingClientRect();
    document.addEventListener('scroll', (e) => {
      if (!outside(e)) return;
      const now = thing?.isConnected ? thing.getBoundingClientRect() : null;
      if (!now || !was || Math.abs(now.top - was.top) > 1 || Math.abs(now.left - was.left) > 1) close();
    }, { capture: true, passive: true, signal });
  }
}
customElements.define('cd-context-menu', CdContextMenu);

/** The context menu, made when first needed. @type {CdContextMenu | null} */
let menu = null;

/**
 * Opens the context menu of a thing. It stands where it takes the thing's
 * theme: in an open modal dialog (the page behind is inert), in a part of the
 * page with a theme of its own (the kit page's), else in <body>.
 * @param {{ el: Element, spec: Actions, items: MenuItem[] }} hit
 * @param {{ point?: { x: number, y: number }, at?: Element }} where
 */
function openContext(hit, where) {
  const host = hit.el.closest('dialog[open], body [data-theme]') ?? document.body;
  if (!menu) menu = /** @type {CdContextMenu} */ (document.createElement('cd-context-menu'));
  if (menu.parentNode !== host) host.append(menu);
  menu.openFor(hit, where);
}

/** Closes the context menu (a right click where there is nothing). */
const closeContext = () => menu?.hide();

/** When the keyboard last opened a menu: the `contextmenu` the same keys may send after is the browser's, not wanted. */
let keyedAt = -Infinity;

/** Listens to right clicks, long presses, Shift+F10 and the Menu key, once for the page. */
function listen() {
  const doc = /** @type {any} */ (globalThis.document);
  if (!doc || doc.cdContextMenu) return;
  doc.cdContextMenu = true;
  document.addEventListener('contextmenu', (e) => {
    if (e.defaultPrevented) return;
    if (performance.now() - keyedAt < 1000) {
      keyedAt = -Infinity;
      e.preventDefault();
      return;
    }
    // Shift: the browser's own menu, always (Back, Reload, Inspect…).
    if (e.shiftKey) return;
    const target = e.target instanceof Element ? e.target : e.target instanceof Node ? e.target.parentElement : null;
    if (onSelection(e.clientX, e.clientY)) return;
    const hit = actionsAt(target);
    if (hit === 'browser') return;
    e.preventDefault();
    if (hit) openContext(hit, { point: { x: e.clientX, y: e.clientY } });
    else closeContext();
  });
  // A press of the pointer: the next contextmenu is the pointer's.
  document.addEventListener('pointerdown', () => { keyedAt = -Infinity; }, { capture: true });
  document.addEventListener('keydown', (e) => {
    const menuKey = e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey);
    if (e.defaultPrevented || !menuKey || e.ctrlKey || e.altKey || e.metaKey) return;
    const focus = document.activeElement instanceof Element && document.activeElement !== document.body ? document.activeElement : null;
    const hit = actionsAt(focus);
    if (hit === 'browser') return;
    e.preventDefault();
    keyedAt = performance.now();
    if (hit && focus) openContext(hit, { at: focus });
  });
}
listen();
