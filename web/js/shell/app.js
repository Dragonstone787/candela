// @ts-check
// The frame around the pages (docs/develop/website-frame.md, "The frame"). index.html
// puts its parts in <cd-app>, around the page (<main>):
//
// - <cd-nav>: the side nav (1100 px and wider: the search button, Home, the
//   pages under their sections, then at the foot the Now row, Modules and
//   Settings), which a button folds to the slim rail (icons, with tooltips;
//   the choice stays), or the rail (600–1099 px: icons with short labels, the
//   Now block behind a button). Above the search, the machine the window
//   controls, when that isn't simply this PC (shell/machines.js);
// - <cd-top-bar> (phones: back, the title, search);
// - <cd-page-header> (shell/header.js) and <cd-banners>, above the page;
// - <cd-tab-bar> (phones: Home, Devices, Lighting, Cooling, More).
//
// The width class (shell/state.js) sets which of them show: css/shell.css,
// with media queries, as the only part of the website that follows the
// window's width; everything inside the page follows its own (container
// queries). <cd-app> says the class in `data-width` (xs … xxl), the layout in
// `data-layout` (phone, rail, side) and, beside the side nav, whether it is
// folded in `data-nav` (full, slim), for themes and tests.

import { CdElement, icon } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { on, viewStart } from '../core.js';
import { fmtPct } from '../lib/format.js';
import { placeBox } from '../lib/place.js';
import { alertsOn, layoutOf, navExtras, navNow, navSlim, newsText, setNavSlim, shown, widthClass } from './state.js';
import { NAV, navHref, navLabel, navSections, navShows, sectionLabel } from './pages.js';
import { header, pageOpened, recheckHeader } from './header.js';
import { banners, dismissBanner } from './banners.js';
import { initSearchKeys, openSearch, preloadSearch } from './search.js';
import { controlled, linkedMachines, machineName, seenText } from './machines.js';
import { now, toggleLights } from './now-state.js';
import { t } from './words.js';

/** @type {Promise<unknown> | null} */
let nowModule = null;
/**
 * The Now block's element (<cd-now>), and the kit's controls it is made of: not
 * part of the start (its state, now-state.js, is). It loads once the first page
 * shows, or when the Now popover opens before that; a <cd-now> shown earlier
 * fills in then.
 */
const loadNow = () => (nowModule ??= import('./now.js'));

/**
 * The kit's menus (kit/menu.js), for the context menus of the navigation's
 * items and the Now row: not part of the start; they load once the first page
 * shows, and the navigation draws again with them.
 * @type {typeof import('../kit/menu.js') | null}
 */
let menus = null;
const loadMenus = () => import('../kit/menu.js').then((m) => {
  menus = m;
  for (const el of document.querySelectorAll('cd-nav, cd-tab-bar')) /** @type {CdElement} */ (el).requestUpdate();
});

/** A page's actions (its link's context menu): open it, here or in a new window. @param {import('./pages.js').NavPage} p */
function pageActions(p) {
  const href = navHref(p.name);
  if (!menus) return nothing;
  return menus.actions({
    name: navLabel(p.name),
    items: [
      { label: t('nav.open'), icon: p.icon, href },
      { label: t('nav.openNew'), icon: 'external', run: () => { window.open(new URL(href, location.href).href, '_blank', 'noopener'); } },
    ],
  });
}

/** The Now row's actions: open the Now block, the lights off or on, the profiles. */
function nowActions() {
  if (!menus) return nothing;
  const on = now.value.brightness > 0.001;
  return menus.actions({
    name: t('now.title'),
    items: () => [
      { label: t('nav.open'), icon: 'lighting', run: () => { /** @type {HTMLElement | null} */ (document.getElementById('shell-now'))?.showPopover(); } },
      { label: on ? t('now.lightsOff') : t('now.lightsOn'), icon: on ? 'lighting-off' : 'lighting', disabled: !now.value.here, run: () => { toggleLights(); } },
      { label: t('now.allProfiles'), icon: 'profiles', href: navHref('profiles') },
    ],
  });
}

/** The brand's picture, from this build's files. */
const BRAND = new URL('../../icon.svg', import.meta.url).href;

/** The rail of a short window, which shows no names (css/shell.css): its tooltip does. */
const SHORT_RAIL = '(min-width: 600px) and (max-width: 1099px) and (max-height: 999px)';

/** Where the machines are linked and paired (Settings › Connections). */
const MACHINES_HREF = '#/settings/connections/pairing';

/** The frame: sets the width class, the layout it has, and whether the side nav is folded. */
export class CdApp extends CdElement {
  willUpdate() {
    const w = widthClass.value;
    const layout = layoutOf(w);
    this.dataset.width = w;
    this.dataset.layout = layout;
    if (layout === 'side') this.dataset.nav = navSlim.value ? 'slim' : 'full';
    else delete this.dataset.nav;
  }

  render() {
    return nothing;
  }
}
customElements.define('cd-app', CdApp);

/**
 * What a navigation item shows beside its name, and says after it: Monitor's
 * alerts on, Settings' newer versions.
 * @param {string} name
 * @returns {{ mark: unknown, said: string } | null}
 */
function itemExtra(name) {
  if (name === 'monitor' && alertsOn.value > 0) {
    const n = alertsOn.value;
    return { mark: html`<span class="shell-count" aria-hidden="true">${n}</span>`, said: t('nav.alerts', { n }) };
  }
  const news = name === 'settings' ? newsText() : '';
  return news ? { mark: html`<span class="shell-dot" aria-hidden="true"></span>`, said: news } : null;
}

/**
 * A page's link in the navigation: its name, then what it has to say ("Monitor,
 * 2 alerts on"); the name stays first, as the label shows it. The slim rail's
 * tooltip (CdNav) shows the same, and the page's key after G.
 * @param {import('./pages.js').NavPage} p
 * @param {string} current  The navigation item on show.
 */
function navItem(p, current) {
  const label = navLabel(p.name);
  const extra = itemExtra(p.name);
  return html`<li><a class="shell-nav-item" data-part="nav-item" data-page=${p.name} href=${navHref(p.name)} ${pageActions(p)}
    aria-label=${extra ? `${label}, ${extra.said}` : nothing}
    aria-current=${p.name === current ? 'page' : nothing}
    data-tip=${label} data-tip-said=${extra?.said ?? nothing} data-tip-keys=${p.key ? `G ${p.key.toUpperCase()}` : nothing}>${icon(p.icon)}<span class="shell-nav-label">${label}</span>${extra?.mark ?? nothing}</a></li>`;
}

/**
 * The pages `which` keeps, each section a list named by its label (the side
 * nav shows the labels; the rails draw a line in their place). `id` keeps the
 * labels' ids apart where two navigations are in the page (the More sheet's).
 * @param {string} current
 * @param {{ which?: (p: import('./pages.js').NavPage) => boolean, id?: string }} [o]
 */
export function navLists(current, { which = () => true, id = 'shell-nav' } = {}) {
  const extras = navExtras.value;
  return navSections((p) => navShows(p, extras) && which(p)).map(({ section, pages }) => {
    const items = repeat(pages, (p) => p.name, (p) => navItem(p, current));
    if (!section) return html`<ul class="shell-nav-list">${items}</ul>`;
    const label = `${id}-${section}`;
    return html`<p class="shell-nav-section" id=${label}>${sectionLabel(section)}</p><ul class="shell-nav-list" aria-labelledby=${label}>${items}</ul>`;
  });
}

/** The foot's pages (Modules, Settings). @param {string} current */
export const footList = (current) => html`<ul class="shell-nav-list">${repeat(NAV.filter((p) => p.foot), (p) => p.name, (p) => navItem(p, current))}</ul>`;

/**
 * The search button (Ctrl+F; Ctrl+K too). It shows Ctrl+F, the key everyone
 * presses to find something, so the habit is seen to work here.
 * @param {boolean} compact  Only the icon and a short label (the rails).
 * @param {boolean} slim  The slim rail, whose tooltip names it.
 */
function searchButton(compact, slim) {
  return html`<button type="button" class="shell-search-btn" data-part="search" aria-keyshortcuts="Control+F Control+K"
    aria-label=${t('search.open')} title=${slim ? nothing : `${t('search.open')} (${t('search.keys')})`}
    data-tip=${t('search.button')} data-tip-keys=${t('search.keys')}
    @click=${() => openSearch()} @pointerenter=${preloadSearch} @focus=${preloadSearch}>${icon('search')}<span class="shell-search-label">${t('search.button')}</span>${compact
      ? nothing : html`<kbd class="shell-search-keys" aria-hidden="true">${t('search.keys')}</kbd>`}</button>`;
}

/** The connection's state, in words. @param {string} conn */
const connText = (conn) => t(/** @type {any} */ (`conn.${['live', 'connecting', 'offline', 'paused'].includes(conn) ? conn : 'connecting'}`));

/**
 * What the Now row says: the profile, and under it what the lights do (the
 * brightness, the quick look covering the profile, or off); while the
 * connection isn't live, that instead.
 */
function nowSummary() {
  const { active, quick, brightness, conn, litAnyway } = now.value;
  const on = brightness > 0.001;
  const pct = fmtPct(brightness * 100);
  // Devices left to another program or to their own lighting stay lit: named.
  const off = litAnyway.length ? t('now.offExcept', { names: litAnyway.join(', ') }) : t('now.lightsAreOff');
  const lights = !on ? off : quick ? t('now.quickAt', { look: quick.name, level: pct }) : t('now.lightingAt', { level: pct });
  return { profile: active || t('now.noProfiles'), sub: conn === 'live' ? lights : connText(conn), on, conn };
}

/** Which machine this window controls, in words. */
function controlsText() {
  const { name, thisPc } = controlled.value;
  return thisPc ? t('machine.controlsHere') : name ? t('machine.controlsRemote', { name }) : t('machine.remote');
}

/**
 * The machine this window controls, above the search, when that is worth
 * saying (shell/machines.js): another computer (its name, marked Remote), or
 * any machine once others are linked, as a button that opens the switcher.
 * On this PC with nothing linked it shows nothing: this PC just works.
 * @param {boolean} slim  The slim rail: the switcher's button alone (another
 *   computer without links is a mark on the brand instead, `brand()`).
 */
function machineRow(slim) {
  const { thisPc } = controlled.value;
  const linked = linkedMachines.value.length > 0;
  if (thisPc && !linked) return nothing;
  const name = machineName();
  // One without a name is called "Remote" already.
  const remote = thisPc || !controlled.value.name ? nothing : html`<span class="shell-machine-mark">${t('machine.remote')}</span>`;
  const said = controlsText();
  if (!linked) {
    if (slim) return nothing;
    return html`<p class="shell-machine" data-part="machine" title=${said}>${icon('k-display', 'shell-machine-icon')}<span class="shell-machine-name">${name}</span>${remote}</p>`;
  }
  return html`<cd-menu class="shell-machine-menu" label=${t('machine.menu')} placement=${slim ? 'right-start' : 'bottom-start'} .items=${machineItems()}>
    <button type="button" class="shell-machine shell-machine-btn" data-part="machine" aria-label=${`${said}. ${t('machine.switch')}`}
      data-tip=${name} data-tip-said=${thisPc || !controlled.value.name ? nothing : t('machine.remote')}>${icon('k-display', 'shell-machine-icon')}<span class="shell-machine-name">${name}</span>${remote}${icon('down', 'shell-machine-caret')}${thisPc
      ? nothing : html`<span class="shell-machine-dot" aria-hidden="true"></span>`}</button>
  </cd-menu>`;
}

/**
 * The switcher's items: the machine on show (checked), the other linked ones
 * with their state (choosing one opens its Candela), then where machines are
 * linked.
 * @returns {import('../kit/menu.js').MenuItem[]}
 */
function machineItems() {
  const here = controlled.value;
  const conn = now.value.conn;
  const list = linkedMachines.value;
  return [
    { group: t('machine.menu') },
    { label: machineName(), detail: [here.thisPc || !here.name ? '' : t('machine.remote'), conn === 'live' ? t('machine.online') : connText(conn)].filter(Boolean).join(' · '),
      radio: true, checked: true,
      dot: conn === 'live' ? 'ok' : conn === 'offline' ? 'bad' : 'off' },
    ...list.map((m) => ({
      label: m.thisPc ? t('machine.thisPc') : m.name,
      detail: m.online ? t('machine.online') : [t('machine.offline'), seenText(m.lastSeen)].filter(Boolean).join(' · '),
      radio: true, checked: false, href: m.address,
      dot: /** @type {'ok' | 'off'} */ (m.online ? 'ok' : 'off'),
    })),
    { separator: true },
    { label: t('machine.manage'), icon: 'link', href: MACHINES_HREF },
  ];
}

/** The brand: Candela, a link to Home; in the slim rail it marks another computer under control. @param {boolean} slim */
function brand(slim) {
  const { thisPc } = controlled.value;
  const mark = slim && !thisPc && !linkedMachines.value.length;
  const label = mark ? `${t('nav.home')}. ${controlsText()}` : t('nav.home');
  return html`<a class="shell-brand" href="#/home" aria-label=${label} data-tip=${mark ? machineName() : 'Candela'}
    data-tip-said=${mark && controlled.value.name ? t('machine.remote') : nothing}><img class="shell-brand-mark" src=${BRAND} alt=""><span class="shell-brand-word">${'Candela'}</span>${mark
      ? html`<span class="shell-machine-dot" aria-hidden="true"></span>` : nothing}</a>`;
}

/**
 * The Now block's opener. The side nav: the Now row (the connection's dot, the
 * profile and what the lights do, opening the block; the lights on or off
 * beside it). The slim rail and the rail: one button. The block itself is in
 * the popover after it.
 * @param {'full' | 'slim' | 'rail'} form
 */
function nowOpener(form) {
  const { profile, sub, on, conn } = nowSummary();
  const here = now.value.here;
  const named = `${t('now.title')}: ${profile}, ${sub}`;
  if (form === 'rail') {
    return html`<button type="button" class="shell-now-btn" data-part="now-row" popovertarget="shell-now" aria-haspopup="dialog" aria-expanded="false"
      aria-label=${t('now.open')} title=${t('now.open')} ${nowActions()}>${icon(on ? 'lighting' : 'lighting-off')}<span class="shell-nav-label">${t('now.title')}</span></button>`;
  }
  if (form === 'slim') {
    return html`<button type="button" class="shell-now-btn" data-part="now-row" popovertarget="shell-now" aria-haspopup="dialog" aria-expanded="false"
      aria-label=${named} data-tip=${profile} data-tip-said=${sub} ${nowActions()}>${icon(on ? 'lighting' : 'lighting-off')}<span class="shell-now-dot" data-state=${conn} aria-hidden="true"></span></button>`;
  }
  return html`<div class="shell-now-row" data-part="now-row" ${nowActions()}>
    <button type="button" class="shell-now-sum" popovertarget="shell-now" aria-haspopup="dialog" aria-expanded="false" aria-label=${named}
      title=${t('now.open')}><span class="shell-now-dot" data-state=${conn} aria-hidden="true"></span><span class="shell-now-sum-text"><span class="shell-now-sum-name">${profile}</span><span class="shell-now-sum-sub">${sub}</span></span>${icon('chev', 'shell-now-sum-chev')}</button>
    <button type="button" class="shell-now-power" aria-pressed=${String(on)} ?disabled=${!here} aria-label=${t('now.lights')}
      title=${here ? (on ? t('now.lightsOff') : t('now.lightsOn')) : t('now.onlyHere')} @click=${() => toggleLights()}>${icon(on ? 'lighting' : 'lighting-off')}</button>
  </div>`;
}

/** The button that folds the side nav to the slim rail, or opens it in full. @param {boolean} slim */
function foldButton(slim) {
  const label = slim ? t('nav.expand') : t('nav.collapse');
  return html`<button type="button" class="shell-fold" data-part="nav-fold" aria-expanded=${String(!slim)} aria-label=${label}
    title=${slim ? nothing : label} data-tip=${label} @click=${() => setNavSlim(!slim)}>${icon('chev', 'shell-fold-icon')}</button>`;
}

/**
 * The side nav, its slim rail, and the rail. The Now block opens as a popover
 * beside the navigation, at its opener, and closes when a page opens or as
 * popovers do (Escape, a click outside). In the slim rail every item has a
 * tooltip beside it (its name, what it says, its keys), for the pointer and the
 * keyboard's focus alike.
 */
export class CdNav extends CdElement {
  /** The tooltip's pending show. @type {ReturnType<typeof setTimeout> | undefined} */
  #tipTimer;
  /** When a tooltip last hid: the next one within a moment shows at once (moving along the rail). */
  #tipHid = 0;
  /** The element whose tooltip shows. @type {HTMLElement | null} */
  #tipFor = null;

  constructor() {
    super();
    // Watched from before it shows: the first look at its size (after the
    // layout, before the paint) places it, so it never shows elsewhere first.
    this.addEventListener('beforetoggle', (e) => {
      const pop = /** @type {HTMLElement} */ (e.target);
      if (pop.matches?.('.shell-now-pop') && /** @type {ToggleEvent} */ (e).newState === 'open') this.#nowSize.observe(pop);
    }, true);
    this.addEventListener('toggle', (e) => this.#toggled(/** @type {ToggleEvent} */ (e)), true);
    this.addEventListener('pointerover', (e) => this.#tipHover(e));
    this.addEventListener('pointerout', (e) => this.#tipLeave(e));
    this.addEventListener('focusin', (e) => {
      const el = this.#tipTarget(e.target);
      if (el?.matches(':focus-visible')) this.#showTip(el);
    });
    this.addEventListener('focusout', () => this.#hideTip());
    this.addEventListener('pointerdown', () => this.#hideTip());
    // A context menu opened from the keyboard stands where the tooltip would.
    this.addEventListener('keydown', (e) => { if (e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey)) this.#hideTip(); });
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'nav';
    // Escape hides a tooltip before anything else hears it; a scroll moves it away.
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && this.#tipFor) {
        e.stopPropagation();
        this.#hideTip();
      }
    }, { capture: true, signal: this.life });
    window.addEventListener('scroll', () => this.#hideTip(), { capture: true, passive: true, signal: this.life });
    // While the navigation must scroll, its lower edge fades as long as there is more below.
    this.addEventListener('scroll', () => this.#markMore(), { capture: true, passive: true, signal: this.life });
    window.addEventListener('resize', () => this.#markMore(), { passive: true, signal: this.life });
  }

  /** Marks the navigation while more of it lies below its edge. */
  #markMore() {
    const nav = this.querySelector('.shell-nav');
    if (!(nav instanceof HTMLElement)) return;
    const more = nav.scrollTop + nav.clientHeight < nav.scrollHeight - 2;
    if (more !== nav.hasAttribute('data-more')) nav.toggleAttribute('data-more', more);
  }

  /** The navigation's right edge: what pops out of it stands beside it. */
  #edge() {
    return /** @type {HTMLElement} */ (this.querySelector('.shell-nav') ?? this).getBoundingClientRect().right;
  }

  /**
   * Where the Now popover opens: beside the navigation, its foot level with
   * its opener's (higher where the window is short), in the window. Placed as
   * it shows, and again whenever its size changes (the block filling in, quick
   * lighting's actions).
   * @param {HTMLElement} pop
   */
  #placeNow(pop) {
    const opener = this.querySelector('[data-part="now-row"]');
    if (!opener || !pop.matches(':popover-open')) return;
    // Home hides the row (css/pages/home.css), and search still opens the block there.
    const r = (opener.getClientRects().length ? opener : this.querySelector('.shell-nav-end') ?? opener).getBoundingClientRect();
    const anchor = { left: r.left, top: r.top, width: this.#edge() - r.left, height: r.height };
    pop.style.setProperty('--pop-max-h', 'none');
    const root = document.documentElement;
    const at = placeBox(anchor, { width: pop.offsetWidth, height: pop.offsetHeight }, { width: root.clientWidth, height: root.clientHeight }, { placement: 'right-end', gap: 8 });
    pop.style.left = `${at.left}px`;
    pop.style.top = `${at.top}px`;
    pop.style.setProperty('--pop-max-h', `${at.maxHeight}px`);
  }

  /** Follows the open Now popover's size. */
  #nowSize = new ResizeObserver((entries) => { for (const e of entries) this.#placeNow(/** @type {HTMLElement} */ (e.target)); });

  /** The Now popover opened or closed: the focus goes in, and back to its opener. @param {ToggleEvent} e */
  #toggled(e) {
    const pop = /** @type {HTMLElement} */ (e.target);
    if (!pop.matches?.('.shell-now-pop')) return;
    const btn = /** @type {HTMLElement | null} */ (this.querySelector('[popovertarget="shell-now"]'));
    btn?.setAttribute('aria-expanded', String(e.newState === 'open'));
    if (e.newState === 'open') {
      this.#hideTip();
      this.#placeNow(pop);
      const focusIn = () => /** @type {HTMLElement | null} */ (pop.querySelector('select, input, button'))?.focus();
      if (customElements.get('cd-now')) focusIn();
      else {
        loadNow().then(() => /** @type {any} */ (pop.querySelector('cd-now'))?.updateComplete)
          .then(() => { if (pop.matches(':popover-open')) focusIn(); }, () => {});
      }
    } else {
      this.#nowSize.unobserve(pop);
      if (pop.contains(document.activeElement) || document.activeElement === document.body) btn?.focus();
    }
  }

  /** Closes the Now popover (a page opened). */
  closeNow() {
    const pop = this.querySelector('.shell-now-pop');
    if (pop?.matches(':popover-open')) /** @type {HTMLElement} */ (pop).hidePopover();
  }

  /** The element under `target` with a tooltip, while the slim rail shows, or the rail in a short window. @param {EventTarget | null} target */
  #tipTarget(target) {
    if (!(target instanceof Element) || !(this.querySelector('.shell-nav[data-slim]') || matchMedia(SHORT_RAIL).matches)) return null;
    return /** @type {HTMLElement | null} */ (target.closest('[data-tip]'));
  }

  /** @param {PointerEvent} e */
  #tipHover(e) {
    if (e.pointerType === 'touch') return;
    const el = this.#tipTarget(e.target);
    if (!el || el === this.#tipFor) return;
    clearTimeout(this.#tipTimer);
    // A moment's rest first; along the rail, one after another at once.
    const wait = Date.now() - this.#tipHid < 400 || this.#tipFor ? 0 : 350;
    this.#tipTimer = setTimeout(() => this.#showTip(el), wait);
  }

  /** @param {PointerEvent} e */
  #tipLeave(e) {
    const el = this.#tipTarget(e.target);
    if (!el || (e.relatedTarget instanceof Node && el.contains(e.relatedTarget))) return;
    clearTimeout(this.#tipTimer);
    if (this.#tipFor === el && !el.matches(':focus-visible')) this.#hideTip();
  }

  /**
   * Shows the tooltip beside `el`: its name, what it says, and its keys. Only
   * seen: the element's own name says the same to a screen reader.
   * @param {HTMLElement} el
   * @param {boolean} [again] a second try, the last
   */
  #showTip(el, again = false) {
    clearTimeout(this.#tipTimer);
    const tip = /** @type {HTMLElement | null} */ (this.querySelector('.shell-tip'));
    if (!tip || !el.isConnected) return;
    const { tip: name = '', tipSaid: said = '', tipKeys: keys = '' } = el.dataset;
    tip.replaceChildren();
    const add = (/** @type {string} */ cls, /** @type {string} */ text) => {
      const span = document.createElement('span');
      span.className = cls;
      span.textContent = text;
      tip.append(span);
      return span;
    };
    add('shell-tip-name', name);
    if (said) add('shell-tip-said', said);
    if (keys) {
      const k = add('shell-tip-keys', '');
      for (const key of keys.split(' ')) k.append(Object.assign(document.createElement('kbd'), { textContent: key }));
    }
    if (!tip.matches(':popover-open')) {
      try {
        tip.showPopover();
      } catch {
        // The focus came back while another popover was still closing, when newer
        // browsers show no other: once that one is through.
        if (!again) this.#tipTimer = setTimeout(() => { if (el.matches(':focus-visible')) this.#showTip(el, true); });
        return;
      }
    }
    const r = el.getBoundingClientRect();
    const root = document.documentElement;
    const at = placeBox({ left: r.left, top: r.top, width: this.#edge() - r.left, height: r.height },
      { width: tip.offsetWidth, height: tip.offsetHeight }, { width: root.clientWidth, height: root.clientHeight }, { placement: 'right', gap: 8 });
    tip.style.left = `${at.left}px`;
    tip.style.top = `${at.top}px`;
    this.#tipFor = el;
  }

  #hideTip() {
    clearTimeout(this.#tipTimer);
    if (!this.#tipFor) return;
    this.#tipFor = null;
    this.#tipHid = Date.now();
    const tip = /** @type {HTMLElement | null} */ (this.querySelector('.shell-tip'));
    if (tip?.matches(':popover-open')) tip.hidePopover();
  }

  willUpdate() {
    // The switcher's menu loads once there is something to switch between.
    if (linkedMachines.value.length) import('../kit/menu.js').catch(() => {});
  }

  updated() {
    this.#markMore();
    // A tooltip goes with its element, and with the slim rail.
    if (this.#tipFor && (!this.#tipFor.isConnected || !this.#tipTarget(this.#tipFor))) this.#hideTip();
  }

  render() {
    const layout = layoutOf(widthClass.value);
    const side = layout === 'side';
    const slim = side && navSlim.value;
    const form = !side ? 'rail' : slim ? 'slim' : 'full';
    const current = navNow.value;
    return html`<div class="shell-nav" ?data-slim=${slim}>
      ${brand(slim)}
      ${side ? machineRow(slim) : nothing}
      ${searchButton(!side || slim, slim)}
      <nav class="shell-pages" aria-label=${t('nav.pages')}>${navLists(current)}</nav>
      <div class="shell-nav-end">
        ${nowOpener(form)}
        <div class="shell-now-pop" id="shell-now" popover="auto" role="dialog" aria-label=${t('now.title')}><cd-now></cd-now></div>
        <nav class="shell-foot" aria-label=${t('nav.foot')}>${footList(current)}</nav>
        ${side ? foldButton(slim) : nothing}
      </div>
      <div class="shell-tip" popover="manual" aria-hidden="true" data-part="tooltip"></div>
    </div>`;
  }
}
customElements.define('cd-nav', CdNav);

/** The phone's top bar: back (on a page under another), the title, search. */
export class CdTopBar extends CdElement {
  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'top-bar';
  }

  render() {
    const { title, crumbs = [] } = header.value;
    const up = crumbs.at(-1);
    return html`<div class="shell-top-bar">
      ${up
        ? html`<a class="icon-btn shell-back" href=${up.href} aria-label=${`${t('nav.back')}: ${up.label}`}>${icon('back')}</a>`
        : html`<a class="shell-top-brand" href="#/home" aria-label=${t('nav.home')}><img class="shell-brand-mark" src=${BRAND} alt=""></a>`}
      <p class="shell-top-title" aria-hidden="true">${title}</p>
      <button type="button" class="icon-btn shell-top-search" data-part="search" aria-label=${t('search.open')} aria-keyshortcuts="Control+F Control+K"
        @click=${() => openSearch()}>${icon('search')}</button>
    </div>`;
  }
}
customElements.define('cd-top-bar', CdTopBar);

/** The phone's tab bar: four pages and More, which opens the others and the Now block in a sheet. */
export class CdTabBar extends CdElement {
  static properties = { moreOpen: { state: true } };

  constructor() {
    super();
    this.moreOpen = false;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'tab-bar';
  }

  async #more() {
    const { openMore } = await import('./more.js');
    openMore(/** @type {HTMLElement} */ (this.querySelector('.shell-more-btn')), (open) => { this.moreOpen = open; });
  }

  render() {
    const current = navNow.value;
    const tabs = NAV.filter((p) => p.tabBar);
    const elsewhere = current !== '' && !tabs.some((p) => p.name === current);
    // More says which of its pages is on show, and what its pages have to say.
    const news = NAV.filter((p) => !p.tabBar && navShows(p, navExtras.value)).map((p) => itemExtra(p.name)).filter((x) => x !== null);
    const said = [t('nav.more'), ...(elsewhere ? [navLabel(current)] : []), ...news.map((x) => x.said)];
    return html`<nav class="shell-tab-bar" aria-label=${t('nav.pages')}>
      ${repeat(tabs, (p) => p.name, (p) => html`<a class="shell-tab" data-page=${p.name} href=${navHref(p.name)} ${pageActions(p)}
        aria-current=${p.name === current ? 'page' : nothing}>${icon(p.icon)}<span>${p.name === 'cooling' ? t('tab.cooling') : navLabel(p.name)}</span></a>`)}
      <button type="button" class="shell-tab shell-more-btn" aria-haspopup="dialog" aria-expanded=${String(this.moreOpen)}
        aria-label=${said.length > 1 ? said.join(', ') : nothing}
        ?data-current=${elsewhere} @click=${() => this.#more()}>${icon('more')}<span>${t('nav.more')}</span>${news.length
          ? html`<span class="shell-dot" aria-hidden="true"></span>` : nothing}</button>
    </nav>`;
  }
}
customElements.define('cd-tab-bar', CdTabBar);

/**
 * The banners about the whole app, under the page header (shell/banners.js);
 * the safety banner is in <body>, over everything.
 */
export class CdBanners extends CdElement {
  connectedCallback() {
    super.connectedCallback();
    this.setAttribute('role', 'region');
  }

  willUpdate() {
    this.hidden = !banners.value.some((b) => b.tone !== 'safety');
  }

  render() {
    const list = banners.value.filter((b) => b.tone !== 'safety');
    return html`${repeat(list, (b) => b.key, (b) => html`<cd-banner tone=${b.tone} .heading=${b.heading} .text=${b.text ?? ''}
      .actions=${b.actions ?? null} ?dismissible=${!!b.dismissible} @close=${() => dismissBanner(b.key)}></cd-banner>`)}`;
  }
}
customElements.define('cd-banners', CdBanners);

/**
 * The focus when the user opens a page: its title in the page header (the
 * header's actions and tabs come next with Tab), else the page.
 */
export function focusPageStart() {
  const title = [...document.querySelectorAll('cd-page-header [data-part="page-title"]')].find((el) => el.getClientRects().length);
  /** @type {HTMLElement | null} */ (title ?? document.getElementById('main'))?.focus({ preventScroll: true });
}

/**
 * Starts the shell; call once, before the first page opens. The navigation and
 * the header follow the page on show (core.js, the `view` event), the header
 * looks again when a part of the page is hidden or shown, the focus goes to the
 * page's title when the user opens one, and the search keys work.
 */
export function startShell() {
  on('view', (/** @type {{ name: string, title: string, rest: string[] }} */ v) => {
    shown.value = { name: v.name, hash: location.hash, rest: v.rest };
    pageOpened(v.name, v.title);
  });
  on('route', () => /** @type {CdNav | null} */ (document.querySelector('cd-nav'))?.closeNow());
  // The Now block and the kit's menus after the first page's frame.
  on('view', () => {
    if (!nowModule) requestAnimationFrame(() => setTimeout(() => loadNow().catch(() => {}), 0));
    if (!menus) requestAnimationFrame(() => setTimeout(() => loadMenus().catch(() => {}), 0));
  });
  // (The element is there before its words are.)
  document.querySelector('cd-banners')?.setAttribute('aria-label', t('banners.label'));
  const main = document.getElementById('main');
  if (main) new MutationObserver(recheckHeader).observe(main, { subtree: true, attributes: true, attributeFilter: ['hidden'] });
  viewStart.focus = focusPageStart;
  initSearchKeys();
}
