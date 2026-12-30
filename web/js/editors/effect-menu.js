// The effect library: the one way to choose an effect. Every effect as a quiet
// card (its moving picture, its name, one line, its styles as small choices on
// it: Rainbow wave in Default or Watercolour), the effect and the style in use
// marked, the effects' groups as a filter, a search. The Lighting page shows it
// over its stage (effectLibrary, placed by pages/lighting-effects.js); elsewhere
// it opens as a wide dialog (openEffectLibrary). Adding a layer and changing a
// layer's effect both choose here. Picking what is in use changes nothing;
// Escape and Close change nothing. What a pick does to a layer is
// lib/effect-words.js's pickedEffect.
//
// The inspector's head shows the layer's effect the same way, with the way
// into the library (effectHead).

import { clamp } from '../lib/util.js';
import { humanize } from '../lib/format.js';
import { h, icon, storage } from '../core.js';
import { openDialog } from '../kit/dialog.js';
import {
  DEFAULT_STYLE, effectHint, fxCategories, fxCategory, matchEffect, styledEffect, styleOf, stylesOf,
} from '../lib/effect-words.js';
import { messages } from '../lib/i18n.js';
import { effectThumb, offered, staticThumb } from './effects.js';

const t = messages('lighting.library', {
  choose: 'Choose an effect',
  chooseEffect: 'Choose effect',
  chooseNow: 'Choose an effect (now {effect})',
  search: 'Search effects',
  none: 'No effect matches. Try another word.',
  show: 'Show',
  effects: 'Effects',
  all: 'All',
  recent: 'Recently used',
  stats: 'Stats',
  other: 'Other',
  inUse: ', in use',
  usesSensor: 'Uses a sensor',
  stylesOf: 'Styles of {name}',
  close: 'Close',
  closeTitle: 'Close (Esc)',
  emptyLinked: 'No layers yet, so the LEDs stay dark.',
  addFirst: 'Choose an effect',
  accent: 'Accent colour',
  accentHelp: 'The effect takes shades of the accent colour (Settings › Appearance) and follows it. Its own colours are kept and come back when this is off.',
  album: 'Album cover',
  albumHelp: 'The effect takes the colours of the cover of the song playing. While there is none, it shows its colours below.',
});

/**
 * The library's words for the layer editor (editors/layers.js keeps its own in
 * English still): the invitation of an empty list of layers, the Accent colour and Album cover switches.
 * @param {'emptyLinked' | 'addFirst' | 'accent' | 'accentHelp' | 'album' | 'albumHelp'} key
 */
export const libraryText = (key) => t(key);

/** @typedef {{ kind: string, style: string } | { extra: string }} EffectChoice */
/**
 * @typedef {{ el: HTMLElement, main: HTMLButtonElement, chips: HTMLButtonElement[], kind: string, cat: string,
 *   name: string, words: string, styles: { id: string, name: string }[], best: string | null }} Item
 */

const RECENT_KEY = 'effects.recent';
/** Keeps `kind` first among the effects picked last in this browser. @param {string} kind */
export function rememberEffect(kind) {
  const was = /** @type {unknown} */ (storage.get(RECENT_KEY, []));
  storage.set(RECENT_KEY, [kind, ...(Array.isArray(was) ? was.filter((k) => k !== kind) : [])].slice(0, 6));
}
/** The effects picked last in this browser, last first. @returns {string[]} */
function recentKinds() {
  const was = /** @type {unknown} */ (storage.get(RECENT_KEY, []));
  return Array.isArray(was) ? was.filter((k) => typeof k === 'string') : [];
}

/**
 * The library. `current`: the layer's effect (null when adding: nothing is in
 * use). `tint(effect)`: the effect in the layer's colours (the accent's, a song's), so
 * the pictures show what a pick makes. `extras`: layers made ready, in a Stats group first (a colour by a
 * temperature): `{ id, title, text, layer }`. `onPick` hears `{ kind, style }`
 * (the effect and style in use too: the caller changes nothing then) or
 * `{ extra }`. With `onClose` it has a head of its own (its title and Close;
 * Escape closes too): the panel over the Lighting page's stage. A dialog has its own.
 * @param {{ effects: any[], current?: any, tint?: (effect: any) => any, extras?: any[], title?: string,
 *   onPick: (c: EffectChoice) => void, onClose?: () => void }} o
 */
export function effectLibrary({ effects, current = null, tint = (effect) => effect, extras = [], title = t('choose'), onPick, onClose }) {
  const curKind = current?.type || null;
  const curStyle = current ? styleOf(current) : null;
  const list = offered(effects, curKind || undefined);
  const recent = recentKinds().filter((k) => list.some((e) => e.kind === k));
  /** @type {ReturnType<typeof effectThumb>[]} */
  const thumbs = [];
  const thumbOf = (/** @type {any} */ eff) => {
    const th = effectThumb(eff, { w: 240, h: 96 });
    thumbs.push(th);
    return th;
  };
  /** Plays a picture while its card is pointed at or has the focus. */
  const liven = (/** @type {HTMLElement} */ el, /** @type {ReturnType<typeof effectThumb>} */ th) => {
    el.addEventListener('pointerenter', () => th.play());
    el.addEventListener('pointerleave', () => th.stop());
    el.addEventListener('focusin', () => th.play());
    el.addEventListener('focusout', (e) => { if (!el.contains(/** @type {Node} */ (e.relatedTarget))) th.stop(); });
  };

  /** @type {Item[]} */
  const items = [];
  for (const x of extras) {
    const th = thumbOf(x.layer?.effect);
    const main = /** @type {HTMLButtonElement} */ (h('button', { type: 'button', class: 'fxp-main', dataset: { role: 'pick' }, title: x.text || null, onclick: () => onPick({ extra: x.id }) },
      h('span', { class: 'fxp-art' }, th.canvas),
      h('span', { class: 'fxp-text' }, h('span', { class: 'fxp-name' }, x.title), h('span', { class: 'fxp-desc' }, x.text || ''), h('span', { class: 'fxp-hint' }, t('usesSensor')))));
    const el = h('div', { class: 'fxp-item', dataset: { extra: x.id } }, main);
    liven(el, th);
    items.push({ el, main, chips: [], kind: '', cat: 'stats', name: x.title, words: `${x.text || ''} stats sensor ${t('stats')} ${t('usesSensor')}`, styles: [], best: null });
  }
  for (const e of list) {
    const on = e.kind === curKind;
    const name = e.name || humanize(e.kind);
    const hint = effectHint(e);
    const styles = stylesOf(e.kind);
    // The picture: the layer's own effect for the one in use, else the effect as it comes.
    const base = tint(on ? current : styledEffect(e, DEFAULT_STYLE));
    const th = thumbOf(base);
    const main = /** @type {HTMLButtonElement} */ (h('button', {
      type: 'button', class: 'fxp-main', 'aria-current': on ? 'true' : null, dataset: { role: 'pick' }, title: e.description || null,
      onclick: () => pick(e.kind, on && curStyle ? curStyle : DEFAULT_STYLE),
    }, h('span', { class: 'fxp-art' }, th.canvas, on ? h('span', { class: 'fxp-check', 'aria-hidden': 'true' }, icon('check')) : null),
    h('span', { class: 'fxp-text' },
      h('span', { class: 'fxp-name' }, name, on ? h('span', { class: 'vh' }, t('inUse')) : null),
      h('span', { class: 'fxp-desc' }, e.description || ''),
      hint ? h('span', { class: 'fxp-hint' }, hint) : null)));
    const chips = styles.map((s) => {
      const mark = on && s.id === curStyle;
      const look = tint(styledEffect(e, s.id));
      const chip = /** @type {HTMLButtonElement} */ (h('button', {
        type: 'button', class: 'fxp-style', 'aria-current': mark ? 'true' : null, dataset: { style: s.id },
        title: s.description || null, onclick: () => pick(e.kind, s.id),
      }, h('span', { class: 'fxp-swatch', 'aria-hidden': 'true' }, staticThumb(look, 22, 14)), h('span', {}, s.name), mark ? h('span', { class: 'vh' }, t('inUse')) : null));
      // The card's picture shows the style while it is pointed at.
      const show = () => { th.set(look); th.play(); };
      const back = () => { th.set(base); };
      chip.addEventListener('pointerenter', show);
      chip.addEventListener('pointerleave', back);
      chip.addEventListener('focus', show);
      chip.addEventListener('blur', back);
      return chip;
    });
    const el = h('div', { class: ['fxp-item', on && 'on'], dataset: { kind: e.kind } }, main,
      chips.length ? h('div', { class: 'fxp-styles', role: 'group', 'aria-label': t('stylesOf', { name }) }, chips) : null);
    liven(el, th);
    items.push({
      el, main, chips, kind: e.kind, cat: fxCategory(e.kind), name,
      words: `${e.kind} ${e.en || ''} ${e.description || ''} ${hint}`, styles, best: null,
    });
  }

  /** @param {string} kind @param {string} style */
  function pick(kind, style) {
    rememberEffect(kind);
    onPick({ kind, style });
  }

  /* ── Search and the groups as a filter ── */

  const search = /** @type {HTMLInputElement} */ (h('input', { type: 'search', placeholder: t('search'), 'aria-label': t('search'), autocomplete: 'off', spellcheck: 'false' }));
  const body = h('div', { class: 'fxp-body', role: 'group', 'aria-label': t('effects') });
  const none = h('p', { class: 'help fxp-none', hidden: true }, t('none'));
  const catLabel = Object.fromEntries([['stats', t('stats')], ...fxCategories(), ['other', t('other')]]);
  const cats = [['all', t('all')], ...(recent.length ? [['recent', t('recent')]] : []), ...(extras.length ? [['stats', t('stats')]] : []),
    ...fxCategories().filter(([k]) => items.some((it) => it.cat === k)),
    ...(items.some((it) => it.cat === 'other') ? [['other', t('other')]] : [])];
  let cat = 'all';
  const countOf = (/** @type {string} */ k) => (k === 'all' ? items.length : k === 'recent' ? recent.length : items.filter((it) => it.cat === k).length);
  const catNav = h('div', { class: 'fxp-cats', role: 'radiogroup', 'aria-label': t('show') });
  for (const [k, label] of cats) {
    const b = h('button', { type: 'button', role: 'radio', class: 'fxp-cat', 'aria-checked': String(k === cat), tabindex: k === cat ? '0' : '-1', dataset: { cat: k } },
      h('span', {}, label), h('span', { class: 'fxp-cat-count' }, String(countOf(k))));
    b.addEventListener('click', () => {
      cat = k;
      for (const x of catNav.children) { x.setAttribute('aria-checked', String(x === b)); x.setAttribute('tabindex', x === b ? '0' : '-1'); }
      render();
    });
    catNav.append(b);
  }
  // Arrow keys move between the groups, as in any group of radio buttons.
  catNav.addEventListener('keydown', (e) => {
    const all = /** @type {HTMLElement[]} */ ([...catNav.children]);
    const i = all.indexOf(/** @type {HTMLElement} */ (document.activeElement));
    const j = { ArrowDown: i + 1, ArrowRight: i + 1, ArrowUp: i - 1, ArrowLeft: i - 1, Home: 0, End: all.length - 1 }[e.key];
    if (i < 0 || j === undefined) return;
    e.preventDefault();
    const next = all[clamp(j, 0, all.length - 1)];
    next.focus();
    next.click();
  });

  /** A group of cards under a heading (none: the filter or a search says what they are). */
  const group = (/** @type {string | null} */ label, /** @type {Item[]} */ its) => h('section', { class: 'fxp-group' },
    label ? h('h3', { class: 'fxp-group-h' }, label, h('span', { class: 'fxp-count' }, String(its.length))) : null,
    h('div', { class: 'fxp-grid' }, its.map((it) => it.el)));
  /** The cards shown now, in their order. @type {Item[]} */
  let shown = [];
  function render() {
    const q = search.value.trim().toLowerCase();
    const inCat = (/** @type {Item} */ it) => cat === 'all' || (cat === 'recent' ? recent.includes(it.kind) : it.cat === cat);
    for (const it of items) { it.best = null; for (const c of it.chips) c.classList.remove('match'); }
    /** @type {HTMLElement[]} */
    let groups;
    if (q) {
      // Searching: one list, the best matches first (a name before a style before the rest).
      const found = items.filter(inCat).map((it, k) => ({ it, k, m: matchEffect(q, it) })).filter((r) => r.m.rank >= 0)
        .sort((a, b) => a.m.rank - b.m.rank || a.k - b.k);
      for (const { it, m } of found) {
        it.best = m.style;
        it.chips.find((c) => c.dataset.style === m.style)?.classList.add('match');
      }
      shown = found.map((r) => r.it);
      groups = shown.length ? [group(null, shown)] : [];
    } else if (cat === 'all') {
      const order = ['stats', ...fxCategories().map(([k]) => k), 'other'];
      groups = [];
      shown = [];
      for (const k of order) {
        const its = items.filter((it) => it.cat === k);
        if (!its.length) continue;
        shown.push(...its);
        groups.push(group(catLabel[k], its));
      }
    } else {
      shown = cat === 'recent' ? recent.map((k) => items.find((it) => it.kind === k)).filter((it) => !!it) : items.filter(inCat);
      groups = shown.length ? [group(null, shown)] : [];
    }
    body.replaceChildren(...groups);
    none.hidden = shown.length > 0;
    requestAnimationFrame(fit);
  }
  /** The cards stretch their pictures: each renders for the size it shows at. */
  const fit = () => { for (const th of thumbs) th.fit(); };
  search.addEventListener('input', render);
  /** Picks the first card shown, in the style the search found. */
  const pickFirst = () => {
    const it = shown[0];
    if (!it) return false;
    (it.chips.find((c) => c.dataset.style === it.best) || it.main).click();
    return true;
  };
  search.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && pickFirst()) e.preventDefault();
    if (e.key === 'ArrowDown') { e.preventDefault(); shown[0]?.main.focus(); }
  });

  /* ── Keys among the cards ──
     Up and Down go to the card above or below (by where it is shown), Left and
     Right through every choice in reading order (a card, its styles, the next
     card), Home and End to the first and last card. */
  body.addEventListener('keydown', (e) => {
    const target = /** @type {HTMLElement} */ (e.target);
    const it = shown.find((x) => x.el.contains(target));
    if (!it) return;
    const stops = shown.flatMap((x) => [x.main, ...x.chips]);
    const at = stops.indexOf(/** @type {HTMLButtonElement} */ (target));
    /** @type {HTMLElement | null | undefined} */
    let next;
    if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') next = stops[clamp(at + (e.key === 'ArrowRight' ? 1 : -1), 0, stops.length - 1)];
    else if (e.key === 'Home') next = shown[0].main;
    else if (e.key === 'End') next = shown[shown.length - 1].main;
    else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      const down = e.key === 'ArrowDown';
      const r = it.main.getBoundingClientRect();
      const cx = r.left + r.width / 2;
      const rows = shown.map((x) => ({ x, r: x.main.getBoundingClientRect() }))
        .filter(({ r: q }) => (down ? q.top > r.top + 4 : q.top < r.top - 4));
      if (!rows.length) { if (!down) next = search; } else {
        const edge = down ? Math.min(...rows.map((o) => o.r.top)) : Math.max(...rows.map((o) => o.r.top));
        const row = rows.filter((o) => Math.abs(o.r.top - edge) < 4);
        row.sort((a, b) => Math.abs(a.r.left + a.r.width / 2 - cx) - Math.abs(b.r.left + b.r.width / 2 - cx));
        next = row[0].x.main;
      }
    } else return;
    e.preventDefault();
    next?.focus();
  });

  /* ── The whole ── */

  const top = h('div', { class: 'fxp-top' }, h('label', { class: 'search' }, icon('search'), search), catNav);
  const scroll = h('div', { class: 'fxp-scroll' }, body, none);
  /** @type {HTMLElement} */
  let el;
  if (onClose) {
    const close = h('button', { type: 'button', class: 'icon-btn fxp-close', 'aria-label': t('close'), title: t('closeTitle'), dataset: { role: 'close-library' }, onclick: () => onClose() }, icon('x'));
    el = h('section', { class: 'fxp panel', 'data-part': 'effect-library', 'aria-label': title },
      h('div', { class: 'fxp-head' }, h('h2', { class: 'fxp-title' }, title), close), top, scroll);
    el.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return;
      e.preventDefault();
      e.stopPropagation();
      onClose();
    });
  } else {
    el = h('div', { class: 'fxp', 'data-part': 'effect-library' }, top, scroll);
  }
  render();
  return {
    el, thumbs, fit,
    /** Puts the focus on the effect in use, or on the search. */
    focus() {
      const it = items.find((x) => x.kind && x.kind === curKind);
      (it ? it.main : search).focus({ preventScroll: true });
      if (it) it.el.scrollIntoView({ block: 'nearest' });
    },
    /** What a dialog gives the focus to: the effect in use, or the search. @returns {HTMLElement} */
    first: () => items.find((x) => x.kind && x.kind === curKind)?.main ?? search,
    /** Stops the pictures (the library goes). */
    stop() { for (const th of thumbs) th.stop(); },
  };
}

/**
 * The library in a wide dialog. Resolves with the choice (`{ kind, style }` or
 * `{ extra }`), or null when closed without one.
 * @param {{ effects: any[], current?: any, tint?: (effect: any) => any, title?: string, extras?: any[] }} o
 * @returns {Promise<EffectChoice | null>}
 */
export function openEffectLibrary({ effects, current = null, tint = undefined, title = t('choose'), extras = [] }) {
  return new Promise((resolve) => {
    /** @type {EffectChoice | null} */
    let result = null;
    const lib = effectLibrary({ effects, current, tint, extras, onPick: (c) => { result = c; dlg.close(); } });
    const ro = new ResizeObserver(() => lib.fit());
    ro.observe(lib.el);
    lib.first().setAttribute('autofocus', '');
    const dlg = openDialog({ heading: title, wide: true, tall: true, cls: 'fx-dialog', body: lib.el, onClose: () => { ro.disconnect(); lib.stop(); resolve(result); } });
  });
}

/**
 * A layer's effect at the top of the inspector: its moving picture, its name
 * (and style), and Choose effect, the way into the library. The returned
 * element has show(effect) to change what the picture shows.
 * @param {{ effect: any, words: string, onChoose: () => void }} o
 */
export function effectHead({ effect, words, onChoose }) {
  const th = effectThumb(effect, { w: 280, h: 48 });
  const el = h('button', {
    type: 'button', class: 'insp-effect', dataset: { role: 'change-effect' }, 'aria-label': t('chooseNow', { effect: words }),
    onclick: () => onChoose(),
  }, h('span', { class: 'insp-thumb' }, th.canvas),
  h('span', { class: 'insp-effect-line' }, h('span', { class: 'insp-effect-name' }, words),
    h('span', { class: 'insp-effect-act', 'aria-hidden': 'true' }, t('chooseEffect'), icon('chev'))));
  // The picture moves while it shows; it renders for the width it is given.
  requestAnimationFrame(() => { th.fit(); th.play(); });
  return Object.assign(el, { show: (/** @type {any} */ eff) => th.set(eff) });
}
