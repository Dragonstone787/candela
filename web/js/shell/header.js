// @ts-check
// The page header (docs/develop/website-frame.md, "The frame"): breadcrumbs, the title, a line
// under it, actions at its end, then tabs. The shell shows one, at the same
// place on every page, above the banners and the page itself; pages say what it
// shows, and this is the one way they do:
//
// - a kit page: <cd-page heading=… description=… .crumbs=… .actions=… .nav=…>
//   (kit/layout.js) puts its head here;
// - an older page: pageHead() (ui.js) gives an element to put in the page,
//   which puts its title, line, actions and tabs here while it is in the page
//   and not hidden;
// - anything else: claimHeader(owner, spec) while `owner` is in the page.
//
// One rule for what it shows, on every page (docs/develop/website-frame.md): the title
// alone (no suffix: a module's or a game's own page may add its state), an
// optional one-sentence line, and the page's sections as tabs. Filters and a
// tab's own tools stay in the page; every tab of a page shows the same header.
//
// The last claim whose owner is in the page and not inside something hidden
// wins (a page that swaps two views by hiding one shows the other's head).
// Without one, the header shows the page's title (core.js, PAGES.x.title).

import { CdElement, icon, setAttr } from '../base/element.js';
import { html, nothing, repeat, signal } from '../base/lit.js';
import { mountCrumbs } from './pages.js';
import { navExtras } from './state.js';
import { t } from './words.js';

/**
 * A breadcrumb: a page above this one, as a link.
 * @typedef {{ label: string, href: string }} Crumb
 */
/**
 * What the header shows. `title` is text (the phone's top bar shows it too);
 * `status` follows it in the heading (a badge: a game's or a module's state);
 * it, `description`, `actions` and `tabs` may be text, a Lit template or DOM nodes.
 * `crumbs` are the pages above this one, shown above the title (none on a page
 * at the top of its navigation item); a page under another page's address
 * (lib/route.js, MOUNTS) has that page's first, and gives only its own.
 * @typedef {{ title?: string, status?: unknown, description?: unknown, crumbs?: Crumb[], actions?: unknown, tabs?: unknown }} HeaderSpec
 */

/** What the header shows now. */
export const header = signal(/** @type {HeaderSpec} */ ({ title: '', crumbs: [] }));

/** What a page shows without a claim of its own (its title), set as it opens. @type {HeaderSpec} */
let base = { title: '', crumbs: [] };
/** @type {{ owner: Element, spec: HeaderSpec }[]} */
const claims = [];
let queued = false;

/** Works out what the header shows, once for all the changes of one task. */
function refresh() {
  if (queued) return;
  queued = true;
  queueMicrotask(() => {
    queued = false;
    for (let i = claims.length - 1; i >= 0; i--) if (!claims[i].owner.isConnected) claims.splice(i, 1);
    const top = claims.findLast((c) => !c.owner.closest('[hidden], [inert]'));
    // A page's own crumbs come after those of the page its address is under.
    const next = top ? { ...base, ...top.spec, crumbs: [...(base.crumbs ?? []), ...(top.spec.crumbs ?? [])] } : { ...base };
    // Pages look again and claim again whenever they draw: only what changed shows anew.
    const now = header.peek();
    if (sameCrumbs(now.crumbs, next.crumbs)) next.crumbs = now.crumbs;
    if (!sameSpec(now, next)) header.value = next;
  });
}

/** @param {Crumb[]} [a] @param {Crumb[]} [b] */
const sameCrumbs = (a = [], b = []) => a.length === b.length && a.every((c, i) => c.label === b[i].label && c.href === b[i].href);
/** @param {HeaderSpec} a @param {HeaderSpec} b */
const sameSpec = (a, b) => /** @type {const} */ (['title', 'status', 'description', 'crumbs', 'actions', 'tabs']).every((k) => a[k] === b[k]);

/**
 * The page `name` opens (core.js, the `view` event): its title, and the pages
 * above it for one under another page's address. A claim of the page's own
 * replaces them.
 * @param {string} name  The router's page name.
 * @param {string} title
 */
export function pageOpened(name, title) {
  base = { title, crumbs: mountCrumbs(name, navExtras.peek()) };
  refresh();
}

/**
 * Shows `spec` in the header while `owner` is in the page and not hidden; a
 * later call for the same owner replaces its spec.
 * @param {Element} owner
 * @param {HeaderSpec} spec
 */
export function claimHeader(owner, spec) {
  const had = claims.find((c) => c.owner === owner);
  if (had) had.spec = spec;
  else claims.push({ owner, spec });
  refresh();
}

/** Ends `owner`'s claim. @param {Element} owner */
export function releaseHeader(owner) {
  const i = claims.findIndex((c) => c.owner === owner);
  if (i >= 0) claims.splice(i, 1);
  refresh();
}

/**
 * Looks again at which claim shows: a part of the page was hidden or shown. The
 * shell watches the page for that (shell/app.js).
 */
export const recheckHeader = refresh;

/**
 * An older page's head (ui.js, pageHead): in the page, it shows nothing itself,
 * and puts `spec` in the header while it is in the page and not hidden.
 */
export class CdHeadClaim extends HTMLElement {
  constructor() {
    super();
    /** @type {HeaderSpec} */
    this.spec = {};
  }

  connectedCallback() { claimHeader(this, this.spec); }

  disconnectedCallback() { releaseHeader(this); }

  /** Changes what it shows (a new title). @param {HeaderSpec} patch */
  update(patch) {
    this.spec = { ...this.spec, ...patch };
    if (this.isConnected) claimHeader(this, this.spec);
  }
}
customElements.define('cd-head-claim', CdHeadClaim);

/**
 * Breadcrumbs: the pages above this one, each a link, in a navigation landmark.
 * `items`: `{ label, href }`.
 */
export class CdBreadcrumbs extends CdElement {
  static properties = { items: { attribute: false } };

  constructor() {
    super();
    /** @type {Crumb[]} */
    this.items = [];
  }

  willUpdate() {
    setAttr(this, 'data-part', 'breadcrumbs');
  }

  render() {
    if (!this.items.length) return nothing;
    return html`<nav class="shell-crumbs" aria-label=${t('header.crumbs')}><ol>${repeat(this.items, (c) => c.href, (c, i) => html`<li>${i
      ? icon('chev', 'shell-crumb-sep') : nothing}<a href=${c.href}>${c.label}</a></li>`)}</ol></nav>`;
  }
}
customElements.define('cd-breadcrumbs', CdBreadcrumbs);

/** A part that shows only when it has something. @param {unknown} v */
const has = (v) => v !== null && v !== undefined && v !== '' && v !== false && !(Array.isArray(v) && !v.length);

/**
 * The page header the shell shows (`header`). The breadcrumbs' row keeps its
 * height when there are none, so the title is at the same place on every page.
 */
export class CdPageHeader extends CdElement {
  render() {
    const { title, status, description, crumbs = [], actions, tabs } = header.value;
    return html`<div class="shell-crumbs-row"><cd-breadcrumbs .items=${crumbs}></cd-breadcrumbs></div>
      <div class="shell-title-row">
        <h1 class="shell-title" data-part="page-title" tabindex="-1"><span class="shell-title-text">${title}</span>${has(status) ? status : nothing}</h1>
        ${has(actions) ? html`<div class="shell-actions">${actions}</div>` : nothing}
      </div>
      ${has(description) ? (description instanceof Node ? description : html`<p class="shell-description">${description}</p>`) : nothing}
      ${has(tabs) ? html`<div class="shell-tabs" data-part="tabs">${tabs}</div>` : nothing}`;
  }
}
customElements.define('cd-page-header', CdPageHeader);
