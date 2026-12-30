// The screen designer's data browser: every value a screen can show, by device as
// everywhere (lib/reading-devices.js: the main readings, then the rest and the
// single pins and cores in closed groups), with a search, the live value beside
// each, and favourites and recent picks on top.
// A click binds the selected element to it, or adds one; dragged onto the
// screen, it becomes a number, gauge, bar or graph where it is dropped
// (lib/lcd-data.js has the sums).

import { h, icon, storage } from '../core.js';
import { fmtValue } from '../lib/format.js';
import { groupName } from '../kit/reading-picker.js';
import { TIME_VALUES, remember, toggleIn } from '../lib/lcd-data.js';
import { readingIndex, searchReadings, withChosen } from '../lib/reading-devices.js';
import { clockName, sensorNameOf, valueName } from '../lib/reading-names.js';
import { signalOptions } from '../lib/signals.js';
import { messages } from '../lib/i18n.js';

const t = messages('screens.data', {
  search: 'Search sensors and values',
  searchPlaceholder: 'CPU, 5090, fan, coolant…',
  favourites: 'Favourites',
  recent: 'Recently used',
  'cat.time': 'Date and time',
  favourite: 'Keep {name} in the favourites',
  noMatch: 'Nothing matches “{q}”.',
  empty: 'No values listed yet: the sensors come with the service.',
  help: 'Click to show it in the selected element, or to add one. Drag it onto the screen to place a number, gauge, bar or graph.',
  noValue: 'no value',
});

const FAVS = 'screens.data.favourites';
const RECENT = 'screens.data.recent';

/** The favourites and the recent picks, names only. */
export const favourites = () => { const l = storage.get(FAVS, []); return Array.isArray(l) ? l : []; };
const recents = () => { const l = storage.get(RECENT, []); return Array.isArray(l) ? l : []; };
/** What an item of dataItems() is called out of its device's list. @param {any} it */
const titleOf = (it) => (it.sensor ? sensorNameOf(it.name, it.title) : valueName(it.title));
/** Notes a pick for "Recently used". @param {string} name */
export const noteUse = (name) => storage.set(RECENT, remember(recents(), name));

/**
 * The data browser.
 * @param {{
 *   items: () => any[],
 *   signals: () => any,
 *   games: () => any,
 *   onPick: (it: any, row: HTMLElement) => void,
 *   onDrop: (it: any, x: number, y: number) => boolean,
 *   current?: () => string | null,
 *   state: { q?: string, open?: Record<string, boolean> },
 * }} o  `items`: dataItems() of `signals` (`GET /api/signals`) and `games`. `onDrop` gets the pointer's place on the page and says whether it was on the screen.
 */
export function dataBrowser(o) {
  const st = o.state;
  st.open ||= {};
  const search = h('input', { type: 'search', class: 'dzd-search', value: st.q || '', placeholder: t('searchPlaceholder'), 'aria-label': t('search'), spellcheck: 'false', autocomplete: 'off', dataset: { role: 'dzd-search' } });
  const list = h('div', { class: 'dzd-list', dataset: { role: 'dzd-list' } });
  const root = h('div', { class: 'dzd stack' }, search, list, h('p', { class: 'help' }, t('help')));

  const shown = (it) => (it.value == null ? t('noValue') : `${fmtValue(it.value, it.unit, it.kind)}${it.unit ? ` ${it.unit}` : ''}`);

  /**
   * A value's row: `name` is its short name under its device, `where` names the
   * device outside it (a search, the favourites).
   * @param {any} it @param {string} [name] @param {string} [where]
   */
  function row(it, name = titleOf(it), where = '') {
    const fav = favourites().includes(it.name);
    const star = h('button', {
      type: 'button', class: ['icon-btn', 'sm', 'dzd-star', fav && 'on'], 'aria-pressed': String(fav), 'aria-label': t('favourite', { name: titleOf(it) }), title: t('favourite', { name: titleOf(it) }),
      onclick: (e) => { e.stopPropagation(); storage.set(FAVS, toggleIn(favourites(), it.name)); render(); },
    }, icon('pin'));
    const r = h('div', {
      class: ['dzd-row', o.current?.() === it.name && 'current', it.value == null && 'quiet'], role: 'button', tabindex: '0', dataset: { role: 'dzd-item', name: it.name },
      title: name === it.name ? it.name : `${name}\n${it.name}`,
    },
    h('span', { class: 'dzd-text' }, h('span', { class: 'dzd-name' }, name), where ? h('span', { class: 'dzd-id' }, where) : null),
    h('span', { class: 'dzd-val', dataset: { name: it.name } }, shown(it)), star);
    r.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); pick(it, r); } });
    dragFrom(r, it);
    return r;
  }

  function pick(it, r) {
    noteUse(it.name);
    o.onPick(it, r);
  }

  /** Dragged a little: a ghost follows the pointer; let go over the screen, it is placed there. */
  function dragFrom(r, it) {
    r.addEventListener('pointerdown', (ev) => {
      if (ev.button !== 0 || /** @type {HTMLElement} */ (ev.target).closest('.dzd-star')) return;
      const x0 = ev.clientX, y0 = ev.clientY;
      let ghost = null;
      r.setPointerCapture(ev.pointerId);
      const move = (e) => {
        if (!ghost && Math.hypot(e.clientX - x0, e.clientY - y0) < 5) return;
        if (!ghost) { ghost = h('div', { class: 'dzd-ghost', 'aria-hidden': 'true' }, titleOf(it)); document.body.append(ghost); }
        ghost.style.left = `${e.clientX + 10}px`;
        ghost.style.top = `${e.clientY + 10}px`;
      };
      const up = (e) => {
        r.removeEventListener('pointermove', move);
        r.removeEventListener('pointerup', up);
        r.removeEventListener('pointercancel', up);
        if (r.hasPointerCapture(e.pointerId)) r.releasePointerCapture(e.pointerId);
        if (ghost) {
          ghost.remove();
          if (e.type === 'pointerup' && o.onDrop(it, e.clientX, e.clientY)) noteUse(it.name);
        } else if (e.type === 'pointerup') pick(it, r);
      };
      r.addEventListener('pointermove', move);
      r.addEventListener('pointerup', up);
      r.addEventListener('pointercancel', up);
    });
  }

  /** A closed list of rows. @param {string} key @param {unknown} label @param {number} n @param {() => Node[]} body @param {string} role */
  function fold(key, label, n, body, role) {
    const det = h('details', { class: 'dzd-cat', open: !!st.open[key], dataset: { role, key } }, h('summary', {}, h('span', { class: 'dzd-dev' }, label), h('span', { class: 'muted' }, String(n))));
    const fill = () => { if (det.open && det.childElementCount === 1) det.append(...body()); };
    fill();
    det.addEventListener('toggle', () => { st.open[key] = det.open; fill(); });
    return det;
  }

  function render() {
    const items = o.items();
    const q = search.value.trim();
    st.q = q;
    /** @type {Map<string, any>} */
    const by = new Map(items.map((it) => [it.name, it]));
    const index = readingIndex(signalOptions(o.signals(), o.games()));
    const time = TIME_VALUES.map((x) => ({ value: x.name, name: clockName(x.name), deviceName: t('cat.time') }));
    const all = [...index.all, ...time].filter((x) => by.has(x.value));
    const parts = [];
    if (!items.length) parts.push(h('p', { class: 'help' }, t('empty')));
    if (q) {
      const found = searchReadings(all, q);
      if (!found.length) parts.push(h('p', { class: 'help' }, t('noMatch', { q })));
      parts.push(...found.slice(0, 200).map((x) => row(by.get(x.value), x.name, x.deviceName || x.group)));
      list.replaceChildren(...parts);
      return;
    }
    const named = new Map(all.map((x) => [x.value, x]));
    for (const [key, names] of [['favourites', favourites()], ['recent', recents().filter((n) => !favourites().includes(n))]]) {
      const its = names.filter((n) => named.has(n));
      if (its.length) parts.push(h('div', { class: 'dzd-sec', dataset: { role: `dzd-${key}` } }, h('div', { class: 'dzd-head' }, t(key)), ...its.map((n) => { const x = named.get(n); return row(by.get(n), x?.name, x?.deviceName); })));
    }
    const current = o.current?.();
    for (const d of withChosen(index.devices, current ? [current] : [])) {
      const rows = (/** @type {any[]} */ l) => l.filter((x) => by.has(x.value)).map((x) => row(by.get(x.value), x.name));
      const groups = /** @type {const} */ (['more', 'detail']).filter((g) => d[g].length);
      parts.push(fold(d.key, d.name, d.main.length + d.more.length + d.detail.length, () => [
        ...rows(d.main), ...groups.map((g) => fold(`${d.key}/${g}`, groupName(d, g), d[g].length, () => rows(d[g]), `dzd-${g}`)),
      ], 'dzd-dev'));
    }
    parts.push(fold('time', t('cat.time'), time.length, () => time.map((x) => row(by.get(x.value))), 'dzd-dev'));
    list.replaceChildren(...parts);
  }

  /** Brings the live values up to date, nothing else. */
  function values() {
    if (!root.isConnected) { clearInterval(timer); return; }
    const by = new Map(o.items().map((it) => [it.name, it]));
    for (const el of list.querySelectorAll('.dzd-val')) {
      const it = by.get(/** @type {HTMLElement} */ (el).dataset.name || '');
      const txt = it ? shown(it) : '';
      if (el.textContent !== txt) el.textContent = txt;
    }
  }

  search.addEventListener('input', render);
  render();
  const timer = setInterval(values, 1000);
  return root;
}
