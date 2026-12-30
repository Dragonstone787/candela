// Dashboard windows: screens shown in a window on a monitor (a small bar display,
// a panel in the case's side). Adding one, and a window's own section on its
// screen page: where it shows, its name and size, and removing it.

import { enc, num } from '../lib/util.js';
import { fitSize, SIZE_PRESETS, screenHref, sizeText } from '../lib/screen-window.js';
import { api, btn, busy, h, icon, LONG_TIMEOUT, reportError, toast } from '../core.js';
import { html, nothing } from '../base/lit.js';
import { openDialog } from '../kit/dialog.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/form-row.js';
import '../kit/help.js';
import '../kit/input.js';
import '../kit/layout.js';
import '../kit/number.js';
import '../kit/select.js';
import { confirmDialog, copyBtn, formRow, note, numberInput, selectInput, textInput } from '../ui.js';
import { messages } from '../lib/i18n.js';

const tr = messages('screens.window', {
  thisMonitor: '{size} · this monitor',
  otherSize: 'Other size…',
  width: 'Width in pixels',
  height: 'Height in pixels',
  use: 'Use this size',
  size: 'Size',
  defaultName: 'Dashboard window',
  added: '{name} added',
  adding: 'Adding…',
  heading: 'Add a dashboard window',
  lead: 'A dashboard, full screen on a monitor.',
  about: 'About dashboard windows',
  aboutText: 'For a small bar display, a panel in the case’s side, or any monitor. You choose its dashboard like any screen’s.',
  name: 'Name',
  sizeHelp: 'The picture’s size in pixels. The Candela app sets it to the monitor’s when it shows the window there.',
  pixels: 'Pixels',
  cancel: 'Cancel',
  add: 'Add window',
  window: 'Window',
  help: 'This screen is a window: Candela shows it full screen on a monitor and draws it only while a window shows it.',
  onWindows: 'On Windows: ',
  onWindowsText: 'in the menu of Candela’s icon in the notification area, choose Dashboard windows, then this window and the monitor.',
  inBrowser: 'In any browser: ',
  inBrowserText: 'open its page, move it to the monitor and double-click it for full screen.',
  openPage: 'Open its page',
  copy: 'Copy the address',
  copied: 'Address copied',
  onlyHere: 'Its name and size can be changed on the PC Candela runs on.',
  changeFailed: 'Couldn\'t change {name}',
  renamed: 'Renamed',
  remove: 'Remove this window',
  removeAsk: 'Remove {name}?',
  removeWhy: 'Its dashboard and settings go with it. A window that shows it says so until you close it.',
  removeYes: 'Remove',
  removed: '{name} removed',
  removeFailed: 'Couldn\'t remove {name}',
  removing: 'Removing…',
  sizeHelpLong: 'The picture’s size in pixels. The Candela app sets it to the monitor’s when it shows the window there; a bigger monitor gets a smaller picture of its shape, stretched.',
  nowSize: 'Now {size}',
});

const WINDOWS = '/api/lcd/windows';
const key = (s) => `${s.width}x${s.height}`;

/** The limits of `GET /api/lcd/windows` (defaults for a service that doesn't say). */
async function loadLimits() {
  try {
    const r = await api.get(WINDOWS);
    if (r?.limits) return r.limits;
  } catch { /* the defaults below */ }
  return { max_windows: 8, min_side: 64, max_side: 7680, max_pixels: 2560 * 1600, max_name: 60 };
}

/** The monitor this browser shows on, in its own pixels (fitted to the limits). */
function thisMonitor(limits) {
  const ratio = window.devicePixelRatio || 1;
  return fitSize(screen.width * ratio, screen.height * ratio, limits);
}

/**
 * A size: common sizes, this monitor's, or one typed in. With `apply`, a choice
 * from the list is taken at once and a typed one with its button; without, the
 * caller reads `get()`.
 */
function sizePicker({ value, limits, onPick, apply = false }) {
  const mon = thisMonitor(limits);
  const opts = SIZE_PRESETS.map((p) => ({ value: key(p), label: `${sizeText(p.width, p.height)} · ${p.label}` }));
  if (!opts.some((o) => o.value === key(mon))) opts.push({ value: key(mon), label: tr('thisMonitor', { size: sizeText(mon.width, mon.height) }) });
  if (!opts.some((o) => o.value === key(value))) opts.unshift({ value: key(value), label: sizeText(value.width, value.height) });
  opts.push({ value: 'other', label: tr('otherSize') });
  let cur = { ...value };
  const side = (v, label) => numberInput({ value: v, min: limits.min_side, max: limits.max_side, step: 1, int: true, label, width: '7em', onChange: () => {} });
  const w = side(value.width, tr('width'));
  const ht = side(value.height, tr('height'));
  const typed = () => ({ width: Math.round(num(Number(w.value), cur.width)), height: Math.round(num(Number(ht.value), cur.height)) });
  const use = apply ? btn(tr('use'), () => onPick(typed()), { sm: true }) : null;
  const custom = h('div', { class: 'inline', hidden: true }, w, h('span', { 'aria-hidden': 'true' }, '×'), ht, use);
  const sel = selectInput({
    options: opts, value: key(value), label: tr('size'),
    onChange: (v) => {
      custom.hidden = v !== 'other';
      if (v === 'other') { w.focus(); return; }
      const [width, height] = v.split('x').map(Number);
      cur = { width, height };
      w.value = String(width);
      ht.value = String(height);
      if (apply) onPick(cur);
    },
  });
  return {
    el: h('div', { class: 'stack' }, sel, custom),
    get: () => (custom.hidden ? cur : typed()),
  };
}

/** Asks for a name and a size and adds the window; `onAdded(window)` follows. */
export async function addWindowDialog({ onAdded }) {
  const limits = await loadLimits();
  let name = tr('defaultName');
  let error = '';
  const mon = thisMonitor(limits);
  const options = SIZE_PRESETS.map((p) => ({ value: key(p), label: `${sizeText(p.width, p.height)} · ${p.label}` }));
  if (!options.some((o) => o.value === key(mon))) options.push({ value: key(mon), label: tr('thisMonitor', { size: sizeText(mon.width, mon.height) }) });
  options.push({ value: 'other', label: tr('otherSize') });
  let pick = key(SIZE_PRESETS[0]);
  /** The size: the one picked, or typed with "Other size…". */
  let size = { width: SIZE_PRESETS[0].width, height: SIZE_PRESETS[0].height };
  const choose = (/** @type {any} */ e) => {
    pick = e.target.value;
    if (pick !== 'other') { const [width, height] = pick.split('x').map(Number); size = { width, height }; }
    dlg.requestUpdate();
    if (pick === 'other') dlg.updateComplete.then(async () => { const w = /** @type {any} */ (dlg.querySelector('cd-number')); await w?.updateComplete; w?.focus(); });
  };
  const side = (/** @type {'width' | 'height'} */ k, /** @type {string} */ label) => html`<cd-number label=${label} hide-label min=${limits.min_side} max=${limits.max_side}
    .value=${size[k]} ?disabled=${pick !== 'other'} @change=${(/** @type {any} */ e) => { size = { ...size, [k]: Math.round(num(e.target.value, size[k])) }; dlg.requestUpdate(); }}></cd-number>`;
  const add = () => /** @type {any} */ (dlg.querySelector('[data-role="add"]')).run(async () => {
    error = '';
    try {
      const w = await api.post(WINDOWS, { name, ...size }, { timeout: LONG_TIMEOUT });
      dlg.close();
      toast(tr('added', { name: w.name }), { kind: 'ok' });
      onAdded(w);
    } catch (e) {
      error = e.message;
    }
    dlg.requestUpdate();
  });
  const dlg = openDialog({
    heading: tr('heading'),
    size: 'm',
    submit: add,
    body: () => html`<cd-stack gap="l">
      <p class="dlg-text">${tr('lead')} <cd-help label=${tr('about')}
        text=${tr('aboutText')}></cd-help></p>
      <cd-form>
        <cd-input autofocus layout="row" label=${tr('name')} maxlength=${limits.max_name} .value=${name} @input=${(/** @type {any} */ e) => { name = e.target.value ?? ''; }}></cd-input>
        <cd-select layout="row" label=${tr('size')} .options=${options} .value=${pick} @change=${choose}
          help=${tr('sizeHelp')}></cd-select>
        <cd-form-row group label=${tr('pixels')} .content=${html`<div class="inline">${side('width', tr('width'))}<span aria-hidden="true">×</span>${side('height', tr('height'))}</div>`}></cd-form-row>
      </cd-form>
      <div role="alert">${error ? html`<cd-note tone="bad" text=${error}></cd-note>` : nothing}</div>
    </cd-stack>`,
    footer: () => html`<cd-button label=${tr('cancel')} @click=${() => dlg.tryClose()}></cd-button>
      <cd-button data-role="add" type="submit" primary label=${tr('add')} busy-label=${tr('adding')}></cd-button>`,
  });
}

/**
 * A dashboard window's own section on its screen page. `here`: the website runs
 * on the PC Candela runs on (only there can it change). `onChanged` reads the
 * screen again, `onRemoved` leaves its page.
 */
export function windowSection(l, { here, onChanged, onRemoved }) {
  const info = l.info || {};
  const page = `${location.origin}/${screenHref(l.id)}`;
  const sec = h('section', { class: 'lcd-sec stack' }, h('h3', { class: 'sec-title' }, icon('k-display'), tr('window')),
    h('p', { class: 'help' }, tr('help')),
    h('ul', { class: 'win-ways' },
      h('li', {}, h('b', {}, tr('onWindows')), tr('onWindowsText')),
      h('li', {}, h('b', {}, tr('inBrowser')), tr('inBrowserText'))),
    h('div', { class: 'inline' },
      h('a', { class: 'btn sm', href: page, target: '_blank', rel: 'noopener' }, icon('external'), h('span', {}, tr('openPage'))),
      copyBtn(page, tr('copy'), tr('copied'))));
  if (!here) {
    sec.append(note(tr('onlyHere')));
    return sec;
  }
  let limits = { min_side: 64, max_side: 7680, max_pixels: 2560 * 1600, max_name: 60 };
  const form = h('div', { class: 'form' });
  sec.append(form);

  async function change(body, what) {
    try {
      await api.patch(`${WINDOWS}/${enc(l.id)}`, body, { timeout: LONG_TIMEOUT });
      toast(what, { kind: 'ok' });
    } catch (e) {
      reportError(e, tr('changeFailed', { name: l.name }));
    }
    onChanged();
  }

  const name = textInput({
    value: l.name, label: tr('name'), maxlength: limits.max_name,
    onChange: (v) => { if (v.trim() && v.trim() !== l.name) change({ name: v }, tr('renamed')); },
  });
  const sizeSlot = h('div');
  const remove = btn(tr('remove'), async () => {
    const ok = await confirmDialog({ title: tr('removeAsk', { name: l.name }), message: tr('removeWhy'), confirm: tr('removeYes') });
    if (!ok) return;
    await busy(remove, async () => {
      try {
        await api.del(`${WINDOWS}/${enc(l.id)}`, { timeout: LONG_TIMEOUT });
        toast(tr('removed', { name: l.name }), { kind: 'ok' });
        onRemoved();
      } catch (e) { reportError(e, tr('removeFailed', { name: l.name })); }
    }, tr('removing'));
  }, { sm: true, danger: true, icon: 'trash' });
  form.append(
    ...formRow(tr('name'), name),
    ...formRow(tr('size'), sizeSlot, tr('sizeHelpLong')),
    h('div', { class: 'full' }, remove));
  const drawSize = () => {
    const picker = sizePicker({
      value: { width: num(info.width, 1920), height: num(info.height, 480) }, limits, apply: true,
      onPick: (s) => { if (s.width !== info.width || s.height !== info.height) change(s, tr('nowSize', { size: sizeText(s.width, s.height) })); },
    });
    sizeSlot.replaceChildren(picker.el);
  };
  drawSize();
  loadLimits().then((x) => { limits = x; name.maxLength = x.max_name; drawSize(); });
  return sec;
}
