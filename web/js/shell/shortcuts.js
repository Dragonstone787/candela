// @ts-check
// The shortcuts of Candela's own window, in one table, and the dialog that lists them
// (`?`; loaded then, by shell/search.js, which runs the ones that work on every page).
// A page's own work where the keys act: on the device, the layer or the curve's point
// that has the focus. Keys that work from any program are hotkeys, on the Keybinds page.

import { html, nothing } from '../base/lit.js';
import { openDialog } from '../kit/dialog.js';
import '../kit/button.js';
import '../kit/hotkey.js';
import '../kit/layout.js';
import { messages } from '../lib/i18n.js';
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
});

/** The arrow keys, each as the service names it. */
const ARROWS = ['Left', 'Right', 'Up', 'Down'];

/** What stands on the keys whose name doesn't say. @type {Record<string, string>} */
const SIGNS = { Equal: '+', Minus: '−' };

/**
 * The shortcuts by where they work. `keys`: each a key as hotkeys are written
 * ("Ctrl+K"); with `then` they are pressed one after the other. `page`: the page
 * (pages.js) a group belongs to.
 * @typedef {{ keys: string[], does: string, then?: boolean }} Shortcut
 * @returns {{ page?: string, heading: string, list: Shortcut[] }[]}
 */
export function shortcuts() {
  const undo = [{ keys: ['Ctrl+Z'], does: t('undo') }, { keys: ['Ctrl+Shift+Z'], does: t('redo') }];
  return [
    { heading: t('everywhere'), list: [{ keys: ['Ctrl+K', 'Ctrl+F'], does: t('search') }, { keys: ['?'], does: t('list') }] },
    { heading: t('open'), list: NAV.filter((p) => p.key).map((p) => ({ keys: ['G', p.key.toUpperCase()], then: true, does: navLabel(p.name) })) },
    { page: 'home', heading: t('editHome', { page: navLabel('home') }), list: undo },
    { page: 'devices', heading: navLabel('devices'), list: [{ keys: ['['], does: t('before') }, { keys: [']'], does: t('after') }] },
    {
      page: 'lighting', heading: navLabel('lighting'), list: [...undo,
        { keys: ['Alt+Up'], does: t('layerUp') }, { keys: ['Alt+Down'], does: t('layerDown') },
        { keys: ['Ctrl+C'], does: t('copyLayer') }, { keys: ['Ctrl+V'], does: t('pasteLayer') }],
    },
    {
      page: 'lighting', heading: t('layout', { page: navLabel('lighting') }), list: [
        { keys: ARROWS, does: t('moveDevice') }, { keys: ARROWS.map((k) => `Alt+${k}`), does: t('sizeDevice') },
        { keys: ['[', ']'], does: t('turnDevice') }, { keys: ['Space'], does: t('view') }],
    },
    { page: 'cooling', heading: t('curve'), list: [{ keys: ARROWS, does: t('movePoint') }, { keys: ['Delete'], does: t('removePoint') }, ...undo] },
    {
      page: 'devices', heading: t('screen'), list: [
        { keys: ARROWS, does: t('moveElement') }, { keys: ['Delete'], does: t('removeElement') },
        { keys: ['Ctrl+A'], does: t('selectAll') }, { keys: ['Ctrl+D'], does: t('duplicate') }, ...undo],
    },
    {
      page: 'osd', heading: t('preview', { page: navLabel('osd') }), list: [
        { keys: ARROWS, does: t('moveOsdLayer') }, { keys: ['Equal', 'Minus'], does: t('zoom') },
        { keys: ['0'], does: t('wholeScreen') }, { keys: ['1'], does: t('realSize') }, { keys: ['L'], does: t('zoomLayer') },
        { keys: ['Space'], does: t('view') }],
    },
  ];
}

/** Lists the shortcuts, those of the page on show right after the ones for every page. */
export function showShortcuts() {
  const here = navOf(location.hash);
  const all = shortcuts();
  const groups = [...all.filter((g) => !g.page), ...all.filter((g) => g.page === here), ...all.filter((g) => g.page && g.page !== here)];
  const row = (/** @type {Shortcut} */ s) => html`<div class="shell-shortcut"><dt>${s.keys.map((k) => html`<cd-keys value=${k} sign=${SIGNS[k] ?? nothing}></cd-keys>`)}</dt><dd>${s.does}</dd></div>`;
  const dlg = openDialog({
    heading: t('title'),
    wide: true,
    cls: 'shell-shortcuts',
    body: html`<cd-grid min="280px" gap="l" pack>${groups.map((g) => html`<cd-section level="3" heading=${g.heading}><dl>${g.list.map(row)}</dl></cd-section>`)}</cd-grid>`,
    footer: html`<cd-button class="left" ghost icon="k-keyboard" label=${t('hotkeys')} href="#/keyboard" @click=${() => dlg.close()}></cd-button>
      <cd-button autofocus label=${t('close')} @click=${() => dlg.close()}></cd-button>`,
  });
}
