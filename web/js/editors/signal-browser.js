// @ts-check
// The signal picker every signal field shares: the text field (any name can be
// typed, with suggestions as before) and a browse button that opens the signal
// browser, a popover where a click on a device shows its readings with their live
// values (kit/reading-picker.js), with a search and the readings used lately.

import { h, icon } from '../core.js';
import { noteSignalUse } from '../kit/reading-picker.js';
import { messages } from '../lib/i18n.js';
import { combobox, openPopover } from '../ui.js';

export { noteSignalUse, recentSignals } from '../kit/reading-picker.js';

const t = messages('shell.signal-browser', {
  title: 'Choose a reading',
  browse: 'Browse readings',
  browseFor: 'Browse readings: {name}',
  none: 'No signals listed; type the signal’s name',
  unlisted: 'Typed into the field, {q} is used as it is.',
});

/**
 * @typedef {{ value: string, title?: string, label?: string, detail?: string, group?: string, unit?: string, sensor?: boolean, section?: string, category?: string }} SignalItem
 */

/**
 * Makes `input` a signal field: typing keeps working (any name, with the usual
 * suggestions) and a browse button beside it opens the signal browser. Put the
 * returned `el` where the input would go.
 * @param {HTMLInputElement} input
 * @param {() => SignalItem[]} source  The items, read again while the browser is open (live values).
 * @param {{ onPick?: (item: SignalItem) => void, emptyText?: string, label?: string, title?: string }} [opts]
 */
export function signalField(input, source, { onPick, emptyText, label, title } = {}) {
  // Named after its field where that has a name: a dialog may have several.
  const own = input.getAttribute('aria-label');
  label ??= own ? t('browseFor', { name: own }) : t('browse');
  const items = () => source() || [];
  // (ui.js has no types: its options are wider than they infer.)
  const combo = combobox(input, items, /** @type {any} */ ({
    onPick: (it) => { noteSignalUse(it.value); onPick?.(it); },
    emptyText: emptyText || t('none'),
  }));
  const browse = h('button', {
    type: 'button', class: 'icon-btn sm sig-browse', 'aria-label': label, title: label, 'aria-haspopup': 'dialog', 'aria-expanded': 'false',
  }, icon('browse'));
  browse.addEventListener('click', () => {
    combo.close();
    openSignalBrowser(browse, items, {
      current: input.value.trim(),
      title,
      onPick: (it) => { input.value = it.value; onPick?.(it); },
    });
  });
  const el = h('span', { class: 'sig-field' }, input, browse);
  const sync = () => { browse.disabled = input.disabled; };
  new MutationObserver(sync).observe(input, { attributes: true, attributeFilter: ['disabled'] });
  sync();
  return { el, browse, combo };
}

/**
 * Opens the signal browser under `anchor`: the devices of this PC, their readings
 * with live values, and a search (<cd-reading-picker>).
 * @param {HTMLElement} anchor
 * @param {() => SignalItem[]} source
 * @param {{ onPick: (item: SignalItem) => void, current?: string, title?: string }} opts
 */
export function openSignalBrowser(anchor, source, { onPick, current = '', title = t('title') }) {
  const picker = /** @type {import('../kit/reading-picker.js').CdReadingPicker} */ (document.createElement('cd-reading-picker'));
  picker.items = source;
  picker.value = current;
  picker.unlisted = t('unlisted');
  const root = h('div', { class: 'sigb' }, h('h2', {}, title), picker);
  const handle = openPopover(anchor, root, { cls: 'sigb-pop', label: title, align: 'end' });
  if (!handle) return null;
  picker.addEventListener('pick', (e) => {
    handle.close();
    onPick(/** @type {CustomEvent} */ (e).detail);
  });
  // Tall: kept on the screen even where neither above nor below has room.
  const r = handle.pop.getBoundingClientRect();
  if (r.bottom > innerHeight - 8) handle.pop.style.top = `${Math.max(8, Math.round(innerHeight - r.height - 8))}px`;
  picker.updateComplete.then(() => picker.focus({ preventScroll: true }));
  return handle;
}
