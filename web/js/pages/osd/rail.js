// The On-screen display page's rail (pages/osd.js): the layers in the order the
// overlay stacks them, one line each with its switch; a group is a bracket that
// holds its layers, and a main group its sub-groups too (brackets inside it, in
// their place among its layers); Add at the bottom. Each row picks its layer or group (the
// chosen one is `aria-current`) and has its context menu (kit/menu.js), the
// same as the layer's in the preview.

import { messages } from '../../lib/i18n.js';
import { groupItems, groupKey, groupOf, groupSummary, layerName, layerSummary, mainGroupOf, parentOf, whenText } from '../../lib/osd.js';
import { knownGames } from '../../editors/program-picker.js';
import { btn, fill, h, icon, keepFocus } from '../../core.js';
import { setActions } from '../../kit/menu.js';
import '../../kit/button.js';
import '../../kit/help.js';
import '../../kit/switch.js';

/** The words it shows, in one place for translations. */
const t = messages('osd.rail', {
  layers: 'Layers',
  about: 'About layers',
  help: 'Each layer is a block of its own with its own place, size and look; later layers lie on top. A group puts layers together, each under (or beside) the one before, and can show only in some games; a layer can also choose its games itself. Right-click a row for more.',
  list: 'Layers and groups',
  add: 'Add',
  undo: 'Undo',
  undoTitle: 'Undo (Ctrl+Z)',
  redo: 'Redo',
  redoTitle: 'Redo (Ctrl+Y)',
  addLabel: 'Add a layer or a group',
  show: 'Show {name}',
  showGroup: 'Show the group {name}',
  empty: 'Empty',
  group: 'Group',
  ownGames: 'Shows in: {when}',
});

/** A layer's icon by its kind. */
export const KIND_ICON = { metrics: 'osd', now_playing: 'music', volume: 'volume', notifications: 'bell' };

/**
 * The rail. `ctx` is the page's.
 * @param {any} ctx
 */
export function createRail(ctx) {
  const list = h('div', { class: 'osds-list', role: 'list', 'aria-label': t('list') });
  const addBtn = btn(t('add'), (e) => ctx.addMenu(/** @type {HTMLElement} */ (e.currentTarget)), { sm: true, icon: 'plus', ghost: true, class: 'osds-add' });
  addBtn.setAttribute('aria-haspopup', 'menu');
  addBtn.setAttribute('aria-expanded', 'false');
  addBtn.setAttribute('aria-label', t('addLabel'));
  const tool = (name, title, run) => /** @type {any} */ (h('cd-button', { small: true, ghost: true, 'icon-only': true, icon: name, label: t(name), title, dataset: { role: name }, onclick: run }));
  const undoBtn = tool('undo', t('undoTitle'), () => ctx.undo());
  const redoBtn = tool('redo', t('redoTitle'), () => ctx.redo());
  const el = h('section', { class: 'osds-rail', 'aria-label': t('layers') },
    h('div', { class: 'osds-rail-head' }, h('h2', {}, t('layers')), h('cd-help', { label: t('about'), text: t('help') }),
      h('span', { class: 'osds-undo' }, undoBtn, redoBtn)),
    list,
    h('div', { class: 'osds-rail-foot' }, addBtn));

  /** The row brought into view last. */
  let shown = null;

  /** A switch of the kit, named for screen readers, its state saved by `onChange`. */
  const sw = (checked, label, onChange) => {
    const s = /** @type {any} */ (document.createElement('cd-switch'));
    s.label = label;
    s.hideLabel = true;
    s.checked = checked;
    s.addEventListener('change', () => onChange(s.checked));
    return s;
  };

  function render() {
    undoBtn.disabled = !ctx.canUndo();
    redoBtn.disabled = !ctx.canRedo();
    const layers = ctx.layers();
    const groups = ctx.groups();
    const selected = ctx.selected();
    const games = knownGames();
    const key = JSON.stringify([layers.map((l) => [l.id, l.name, l.kind, l.enabled, l.group, l.when, l.programs, layerSummary(l)]), groups, selected, games.length]);
    if (list.dataset.key === key) return;
    list.dataset.key = key;
    const layerRow = (l, nested) => {
      const name = layerName(l);
      const own = l.when && l.when !== 'group' && !(l.when === 'always' && !groupOf(ctx.settings(), l)) ? whenText(l.when, l.programs, games) : '';
      const row = h('div', {
        class: ['osdp-layer-row', 'osds-row', nested && 'nested', l.id === selected && 'selected', !l.enabled && 'off'],
        role: 'listitem', dataset: { id: l.id }, title: [layerSummary(l), own].filter(Boolean).join(' · '),
      },
      h('span', { class: 'osdp-kind' }, icon(KIND_ICON[l.kind] || 'layers')),
      h('button', { type: 'button', class: 'osdp-layer-pick', 'aria-current': l.id === selected ? 'true' : null, onclick: () => ctx.select(l.id) },
        h('span', { class: 'osdp-layer-name' }, name)),
      own ? h('span', { class: 'osds-mark', title: own, role: 'img', 'aria-label': t('ownGames', { when: own }) }, icon('games')) : h('span', { class: 'osds-mark' }),
      sw(!!l.enabled, t('show', { name }), (on) => ctx.setLayerOn(l.id, on)));
      setActions(row, ctx.menuOf(l.id));
      return row;
    };
    const groupBox = (g, items, nested = false) => {
      const k = groupKey(g.id);
      const name = g.name || t('group');
      const on = g.enabled !== false;
      const parent = nested ? parentOf(ctx.settings(), g) : null;
      const when = whenText(g.when, g.programs, games, parent);
      const named = g.when === 'only' || g.when === 'except' || g.when === 'games';
      const row = h('div', {
        class: ['osdp-layer-row', 'osds-row', 'group', nested && 'nested', k === selected && 'selected', !on && 'off'],
        role: 'listitem', dataset: { id: k }, title: `${when} · ${groupSummary(g, layers, groups)}`,
      },
      h('span', { class: 'osdp-kind' }, icon('folder')),
      h('button', { type: 'button', class: 'osdp-layer-pick', 'aria-current': k === selected ? 'true' : null, onclick: () => ctx.select(k) },
        h('span', { class: 'osdp-layer-name' }, name)),
      named ? h('span', { class: 'osds-mark', title: when, role: 'img', 'aria-label': t('ownGames', { when }) }, icon('games')) : h('span', { class: 'osds-mark' }),
      sw(on, t('showGroup', { name }), (v) => ctx.setGroupOn(g.id, v)));
      setActions(row, ctx.menuOf(k));
      const holds = k === selected || items.some((it) => (it.kind === 'layer' ? it.item.id === selected : groupKey(it.item.id) === selected || it.members.some((m) => m.id === selected)));
      return h('div', { class: ['osds-group', nested && 'sub', holds && 'holds', !on && 'off'], role: 'presentation', dataset: { group: g.id } },
        row,
        h('div', { class: 'osds-group-body', role: 'presentation' },
          ...(items.length
            ? items.map((it) => (it.kind === 'layer' ? layerRow(it.item, true) : groupBox(it.item, it.members.map((m) => ({ kind: 'layer', item: m })), true)))
            : [h('div', { class: 'osds-row osds-group-empty', role: 'listitem' }, t('empty'))])));
    };
    const rows = [];
    const done = new Set();
    const settings = ctx.settings();
    for (const l of layers) {
      const g = mainGroupOf(settings, l);
      if (!g) { rows.push(layerRow(l, false)); continue; }
      if (done.has(g.id)) continue;
      done.add(g.id);
      rows.push(groupBox(g, groupItems(settings, g)));
    }
    for (const g of groups) if (!done.has(g.id) && !parentOf(settings, g)) rows.push(groupBox(g, groupItems(settings, g)));
    const top = list.scrollTop;
    keepFocus(list, () => fill(list, ...rows));
    list.scrollTop = top;
    if (selected !== shown) {
      shown = selected;
      reveal(list.querySelector('.osds-row.selected'));
    }
  }

  /** A row newly picked (in the picture, or just added) comes into the list's own view; the page stays where it is. */
  function reveal(row) {
    if (!row) return;
    const at = row.getBoundingClientRect();
    const box = list.getBoundingClientRect();
    if (at.top < box.top) list.scrollTop -= box.top - at.top;
    else if (at.bottom > box.bottom) list.scrollTop += at.bottom - box.bottom;
  }

  return { el, render, addBtn };
}
