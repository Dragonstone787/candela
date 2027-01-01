// @ts-check
// The shortcuts of Candela's own window, in one table, and the dialog that lists them
// (`?`; loaded then, by shell/search.js, which runs the ones that work on every page).
// A page's own work where the keys act: on the device, the layer or the curve's point
// that has the focus. Keys that work from any program are hotkeys, on the Keybinds page.

import { html, nothing } from '../base/lit.js';
import { openDialog } from '../kit/dialog.js';
import '../kit/button.js';
import '../kit/hotkey.js';
import '../kit/input.js';
import '../kit/layout.js';
import { messages } from '../lib/i18n.js';
import { keyLayout, keySign } from '../lib/key-signs.js';
import { NAV, navLabel, navOf } from './pages.js';

const t = messages('shell.shortcuts', {
  title: 'Shortcuts in this window',
  hotkeys: 'Hotkeys for other programs',
  close: 'Close',
  everywhere: 'On every page',
  open: 'Open a page',
  search: 'Search',
  list: 'This list',
  undo: 'Undo',
  redo: 'Redo',
  before: 'The device before',
  after: 'The device after',
  layerUp: 'Layer up',
  layerDown: 'Layer down',
  copyLayer: 'Copy the layer',
  pasteLayer: 'Paste a layer',
  layout: '{page}: Arrange',
  moveDevice: 'Move the device 1 mm, with Shift 10 mm',
  sizeDevice: 'Change its size',
  turnDevice: 'Turn it by 15°, with Shift by 1°',
  view: 'Hold and drag to move the view',
  curve: 'On a point of a curve',
  movePoint: 'Move the point, with Shift in bigger steps',
  removePoint: 'Remove the point',
  screen: 'In the screen designer',
  duplicate: 'Duplicate',
  selectAll: 'Select everything',
  moveElement: 'Move what is selected, with Shift by the grid',
  removeElement: 'Remove what is selected',
  editHome: '{page}: Edit',
  preview: '{page}: Preview',
  moveOsdLayer: 'Move the layer by a pixel, with Shift by ten',
  zoom: 'Zoom in and out',
  wholeScreen: 'The whole screen',
  realSize: 'Real size',
  zoomLayer: 'The selected layer',
  rescue: 'Back to Candela’s own look, if a theme can’t be read',
  menu: 'The menu of what has the focus',
  escape: 'Close a dialog, a menu or search',
  inSearch: 'In search',
  openResult: 'Open the chosen result',
  openBeside: 'Open it in a new window',
  copyValue: 'Copy a reading’s value',
  addPoint: 'Add a point',
  reading: 'On a reading in a card',
  graph: 'Show it in a graph',
  find: 'Find a shortcut',
  noneMatch: 'No shortcut matches',
});

/** The arrow keys, each as the service names it. */
const ARROWS = ['Left', 'Right', 'Up', 'Down'];

/** What stands on the keys whose name doesn't say. @type {Record<string, string>} */
const SIGNS = { Equal: '+', Minus: '−' };

/** Keys meant by their place, with what stands on them on a US keyboard: the layout names them. @type {Record<string, string>} */
const PLACES = { BracketLeft: '[', BracketRight: ']' };

/** What stands on `key`. @param {string} key */
const signOf = (key) => (PLACES[key] ? keySign(key, PLACES[key]) : SIGNS[key]);

/**
 * The shortcuts by where they work. `keys`: each a key as hotkeys are written
 * ("Ctrl+K"); with `then` they are pressed one after the other. `page`: the page
 * (pages.js) a group belongs to.
 * @typedef {{ keys: string[], does: string, then?: boolean }} Shortcut
 * @returns {{ page?: string, heading: string, list: Shortcut[] }[]}
 */
export function shortcuts() {
  const undo = [{ keys: ['Ctrl+Z'], does: t('undo') }, { keys: ['Ctrl+Shift+Z'], does: t('redo') }];
  // The editors that redo with Ctrl+Y as well (the fan curve doesn't).
  const undoY = [undo[0], { keys: ['Ctrl+Shift+Z', 'Ctrl+Y'], does: t('redo') }];
  return [
    {
      heading: t('everywhere'), list: [
        // The rescue key first: it only helps if one has seen it before a theme makes the window unreadable.
        { keys: ['Ctrl+Shift+Alt+R'], does: t('rescue') },
        { keys: ['Ctrl+K', 'Ctrl+F'], does: t('search') }, { keys: ['?'], does: t('list') },
        { keys: ['Shift+F10', 'Menu'], does: t('menu') }, { keys: ['Escape'], does: t('escape') }],
    },
    { heading: t('open'), list: NAV.filter((p) => p.key).map((p) => ({ keys: ['G', p.key.toUpperCase()], then: true, does: navLabel(p.name) })) },
    {
      heading: t('inSearch'), list: [
        { keys: ['Enter'], does: t('openResult') }, { keys: ['Ctrl+Enter'], does: t('openBeside') }, { keys: ['Ctrl+C'], does: t('copyValue') }],
    },
    { page: 'home', heading: t('editHome', { page: navLabel('home') }), list: undoY },
    { page: 'devices', heading: navLabel('devices'), list: [{ keys: ['BracketLeft'], does: t('before') }, { keys: ['BracketRight'], does: t('after') }] },
    {
      page: 'lighting', heading: navLabel('lighting'), list: [...undoY,
        { keys: ['Alt+Up'], does: t('layerUp') }, { keys: ['Alt+Down'], does: t('layerDown') },
        { keys: ['Ctrl+C'], does: t('copyLayer') }, { keys: ['Ctrl+V'], does: t('pasteLayer') }],
    },
    {
      page: 'lighting', heading: t('layout', { page: navLabel('lighting') }), list: [
        { keys: ARROWS, does: t('moveDevice') }, { keys: ARROWS.map((k) => `Alt+${k}`), does: t('sizeDevice') },
        { keys: ['BracketLeft', 'BracketRight'], does: t('turnDevice') }, { keys: ['Space'], does: t('view') }],
    },
    {
      page: 'cooling', heading: t('curve'), list: [{ keys: ARROWS, does: t('movePoint') }, { keys: ['Equal'], does: t('addPoint') },
        { keys: ['Delete', 'Minus'], does: t('removePoint') }, ...undo],
    },
    { page: 'monitor', heading: t('reading'), list: [{ keys: ['G'], does: t('graph') }] },
    {
      page: 'devices', heading: t('screen'), list: [
        { keys: ARROWS, does: t('moveElement') }, { keys: ['Delete'], does: t('removeElement') },
        { keys: ['Ctrl+A'], does: t('selectAll') }, { keys: ['Ctrl+D'], does: t('duplicate') }, ...undoY],
    },
    {
      page: 'osd', heading: t('preview', { page: navLabel('osd') }), list: [
        { keys: ARROWS, does: t('moveOsdLayer') }, { keys: ['Equal', 'Minus'], does: t('zoom') },
        { keys: ['0'], does: t('wholeScreen') }, { keys: ['1'], does: t('realSize') }, { keys: ['L'], does: t('zoomLayer') },
        { keys: ['Space'], does: t('view') }],
    },
  ];
}

/**
 * Shows only the shortcuts whose keys, what they do or their group hold the
 * text typed in the list's field.
 * @param {Event} e
 */
function find(e) {
  const field = /** @type {HTMLElement & { value: string }} */ (e.currentTarget);
  const box = field.closest('.shell-shortcuts');
  if (!box) return;
  const want = String(field.value ?? '').trim().toLocaleLowerCase();
  let any = false;
  for (const section of box.querySelectorAll('cd-section')) {
    const group = String(section.getAttribute('heading') ?? '').toLocaleLowerCase();
    let shown = 0;
    for (const row of section.querySelectorAll('.shell-shortcut')) {
      const keys = [...row.querySelectorAll('kbd')].map((k) => k.textContent).join(' ');
      const hit = !want || `${group} ${keys} ${row.querySelector('dd')?.textContent ?? ''}`.toLocaleLowerCase().includes(want);
      /** @type {HTMLElement} */ (row).hidden = !hit;
      if (hit) shown++;
    }
    /** @type {HTMLElement} */ (section).hidden = !shown;
    if (shown) any = true;
  }
  const none = box.querySelector('.shell-shortcuts-none');
  if (none instanceof HTMLElement) none.hidden = any;
}

/** Lists the shortcuts, those of the page on show right after the ones for every page. */
export async function showShortcuts() {
  // The names of the keys meant by their place, from the keyboard's layout; a short wait at most.
  await Promise.race([keyLayout(), new Promise((ok) => setTimeout(ok, 300))]);
  const here = navOf(location.hash);
  const all = shortcuts();
  const groups = [...all.filter((g) => !g.page), ...all.filter((g) => g.page === here), ...all.filter((g) => g.page && g.page !== here)];
  const row = (/** @type {Shortcut} */ s) => html`<div class="shell-shortcut"><dt>${s.keys.map((k) => html`<cd-keys value=${k} sign=${signOf(k) ?? nothing}></cd-keys>`)}</dt><dd>${s.does}</dd></div>`;
  const dlg = openDialog({
    heading: t('title'),
    wide: true,
    cls: 'shell-shortcuts',
    body: html`<cd-input type="search" class="shell-shortcuts-find" label=${t('find')} hide-label placeholder=${t('find')} @input=${(/** @type {Event} */ e) => find(e)}></cd-input>
      <p class="shell-shortcuts-none" role="status" hidden>${t('noneMatch')}</p>
      <cd-grid min="280px" gap="l" pack>${groups.map((g) => html`<cd-section level="3" heading=${g.heading}><dl>${g.list.map(row)}</dl></cd-section>`)}</cd-grid>`,
    footer: html`<cd-button class="left" ghost icon="k-keyboard" label=${t('hotkeys')} href="#/keyboard" @click=${() => dlg.close()}></cd-button>
      <cd-button autofocus label=${t('close')} @click=${() => dlg.close()}></cd-button>`,
  });
}
