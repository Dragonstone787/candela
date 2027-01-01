// Shared controls: menus, comboboxes, inputs, filters, panels, page
// headers and form rows.

import { clamp, num, uid } from './lib/util.js';
import { decimalsFor, fmtNum, humanize } from './lib/format.js';
import { readAsText, readTyped, stepNumber } from './lib/number.js';
import { messages } from './lib/i18n.js';
import { zoneName } from './lib/reading-names.js';
import { normHex } from './lib/color.js';
import { maskPrivate } from './lib/private.js';
import { selectCommit } from './lib/select-commit.js';
import { holdFingerInput } from './lib/finger-slider.js';
import { html } from './base/lit.js';
import { confirmDialog as kitConfirm, openDialog as kitDialog } from './kit/dialog.js';
import './kit/input.js';
import './kit/layout.js';
import { hidePrivate } from './kit/secret.js';
import './shell/header.js';
import {
  btn, busy, closePopups, fill, h, icon, mountPop, placePop, popups, setProps,
  tabbables, toast, trapFocus,
} from './core.js';

// The words of the shared controls (lib/i18n.js). This module loads before any
// translation: tr() is called only as the controls are made.
const tr = messages('shell.ui', {
  cancel: 'Cancel',
  save: 'Save',
  nothingToShow: 'Nothing to show',
  noSuggestions: 'No suggestions; you can type any name',
  inPercent: '{label} in percent',
  inUnit: '{label} in {unit}',
  unknown: '{value} (unknown)',
  colour: 'Colour',
  hexCode: '{label}, hex code',
  devices: 'Devices',
  allDevices: 'All devices',
  onlySome: 'Only some',
  ownEffects: 'own effects',
  notConnected: '{id} (not connected)',
  noDevice: 'No device chosen, so this has no effect.',
  noDevices: 'No devices found.',
  zones: 'Zones',
  allZones: 'All zones',
  zone: 'Zone {n}',
  zoneGone: 'Zone {n} (not there now)',
  noZone: 'No zone chosen, so this layer shows nowhere.',
  noZones: 'This device has no zones.',
  leds: { one: '{n} LED', other: '{n} LEDs' },
  needsNewer: '{what} needs a newer version of the Candela service. Everything else keeps working.',
  moreInfo: 'More information',
  copy: 'Copy',
  copied: 'Copied',
  copyFailed: 'Copy failed',
  about: 'About {label}',
  aboutSetting: 'About this setting',
  unsavedChanges: 'Unsaved changes',
  saving: 'Saving…',
  saved: 'Saved',
  notSaved: 'Not saved',
});

/* ─── Dialogs ─── */

/**
 * The kit's question (kit/dialog.js), with `title` for its heading.
 * @param {{ title: string, message: unknown, details?: unknown, confirm?: string, cancel?: string, danger?: boolean }} opts
 * @returns {Promise<boolean>}
 */
export const confirmDialog = ({ title, ...opts }) => kitConfirm({ heading: title, ...opts });

/**
 * Asks for a name; resolves with it, or null when the dialog is closed without
 * one. `validate` says what is wrong with a name ('' when it will do); `hint`
 * is a line about the name as it is typed (that it replaces another).
 * @param {{ title: string, label: string, value?: string, placeholder?: string, confirm?: string, help?: string | null,
 *   validate?: ((name: string) => string | null | undefined) | null, hint?: ((name: string) => string) | null }} opts
 * @returns {Promise<string | null>}
 */
export function promptDialog({ title, label, value = '', placeholder = '', confirm = tr('save'), help = '', validate = null, hint = null }) {
  return new Promise((resolve) => {
    /** @type {string | null} */
    let result = null;
    let name = value;
    let error = '';
    const dlg = kitDialog({
      heading: title,
      body: () => html`<cd-input class="warn-status" autofocus label=${label} maxlength="64" placeholder=${placeholder} .value=${name} help=${help || ''}
        status=${hint?.(name.trim()) || ''} error=${error}
        @input=${(/** @type {Event} */ e) => { name = /** @type {any} */ (e.target).value ?? ''; error = ''; dlg.requestUpdate(); }}></cd-input>`,
      footer: () => html`<cd-button label=${tr('cancel')} @click=${() => dlg.close()}></cd-button>
        <cd-button label=${confirm} primary type="submit"></cd-button>`,
      submit: () => {
        const v = name.trim();
        error = validate?.(v) || '';
        if (error) {
          dlg.requestUpdate();
          /** @type {HTMLElement | null} */ (dlg.querySelector('cd-input'))?.focus();
          return;
        }
        result = v;
        dlg.close();
      },
      onClose: () => resolve(result),
    });
  });
}

/* ─── Popovers: menus and comboboxes ─── */

/** A menu of actions. items: [{label, detail, icon, onSelect, disabled} | {group}] */
export function openMenu(anchor, items, { align = 'start' } = {}) {
  if (anchor.getAttribute('aria-expanded') === 'true') { closePopups(); return; }
  closePopups();
  const pop = h('div', { class: 'pop menu', role: 'menu' });
  for (const it of items) {
    if (it.group) { pop.append(h('div', { class: 'opt-group', role: 'presentation' }, it.group)); continue; }
    pop.append(h('button', {
      class: 'menu-item', type: 'button', role: 'menuitem', tabindex: '-1', disabled: it.disabled,
      onclick: () => { close(); anchor.focus(); it.onSelect(); },
    }, it.icon ? icon(it.icon) : null,
    h('span', { class: 'mi-text' }, h('span', { class: 'mi-label' }, it.label), it.detail ? h('span', { class: 'mi-detail' }, it.detail) : null)));
  }
  if (!items.length) pop.append(h('div', { class: 'opt-empty' }, tr('nothingToShow')));
  mountPop(pop, anchor);
  placePop(pop, anchor, align);
  const buttons = [...pop.querySelectorAll('button:not(:disabled)')];
  buttons[0]?.focus();
  const onKey = (e) => {
    const i = buttons.indexOf(document.activeElement);
    if (e.key === 'ArrowDown') { e.preventDefault(); buttons[(i + 1) % buttons.length]?.focus(); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); buttons[(i - 1 + buttons.length) % buttons.length]?.focus(); }
    else if (e.key === 'Home') { e.preventDefault(); buttons[0]?.focus(); }
    else if (e.key === 'End') { e.preventDefault(); buttons.at(-1)?.focus(); }
    else if (e.key === 'Escape') { e.preventDefault(); close(); anchor.focus(); }
    else if (e.key === 'Tab') close();
  };
  const onDown = (e) => { if (!pop.contains(e.target) && !anchor.contains(e.target)) close(); };
  pop.addEventListener('keydown', onKey);
  document.addEventListener('pointerdown', onDown, true);
  window.addEventListener('resize', close);
  anchor.setAttribute('aria-expanded', 'true');
  function close() {
    if (!popups.has(close)) return;
    popups.delete(close);
    pop.remove();
    document.removeEventListener('pointerdown', onDown, true);
    window.removeEventListener('resize', close);
    anchor.setAttribute('aria-expanded', 'false');
  }
  popups.add(close);
}

/**
 * Turns a text input into a combobox with a filtered suggestion list.
 * source() returns [{value, label?, detail?, group?}], grouped items contiguous.
 */
export function combobox(input, source, { onPick, emptyText = tr('noSuggestions') } = {}) {
  const listId = uid('lb');
  setProps(input, { role: 'combobox', 'aria-autocomplete': 'list', 'aria-expanded': 'false', 'aria-controls': listId, autocomplete: 'off', spellcheck: 'false' });
  let pop = null;
  let items = [];
  let active = -1;
  let filtering = false;

  function render() {
    if (!pop) return;
    const words = filtering ? input.value.trim().toLowerCase().split(/\s+/).filter(Boolean) : [];
    const all = source() || [];
    const text = (it) => `${it.value} ${it.title || ''} ${it.label || ''} ${it.group || ''}`.toLowerCase();
    items = (words.length ? all.filter((it) => { const t = text(it); return words.every((w) => t.includes(w)); }) : all).slice(0, 300);
    if (active >= items.length) active = items.length - 1;
    fill(pop);
    if (!items.length) pop.append(h('div', { class: 'opt-empty' }, emptyText));
    let group;
    items.forEach((it, i) => {
      if (it.group && it.group !== group) {
        group = it.group;
        pop.append(h('div', { class: 'opt-group', role: 'presentation' }, group));
      }
      pop.append(h('div', {
        class: 'opt', role: 'option', id: `${listId}-${i}`, 'aria-selected': String(i === active),
        onpointerdown: (e) => { e.preventDefault(); pick(i); },
      }, h('span', { class: 'opt-value' }, it.title || it.value),
      it.title ? h('span', { class: 'opt-label' }, it.label || it.value) : it.label ? h('span', { class: 'opt-label' }, it.label) : null,
      it.detail != null && it.detail !== '' ? h('span', { class: 'opt-detail' }, it.detail) : null));
    });
  }
  function place() { if (pop) { pop.style.minWidth = `${Math.max(220, input.offsetWidth)}px`; placePop(pop, input); } }
  function open() {
    if (pop) return;
    closePopups();
    pop = h('div', { class: 'pop combo', role: 'listbox', id: listId });
    mountPop(pop, input);
    active = -1;
    render();
    place();
    input.setAttribute('aria-expanded', 'true');
    window.addEventListener('scroll', place, true);
    window.addEventListener('resize', place);
    popups.add(close);
  }
  function close() {
    if (!pop) return;
    pop.remove();
    pop = null;
    popups.delete(close);
    input.setAttribute('aria-expanded', 'false');
    input.removeAttribute('aria-activedescendant');
    window.removeEventListener('scroll', place, true);
    window.removeEventListener('resize', place);
  }
  function pick(i) {
    const it = items[i];
    if (!it) return;
    input.value = it.value;
    close();
    onPick?.(it);
  }
  function move(d) {
    if (!items.length) return;
    active = (active + d + items.length) % items.length;
    for (const el of pop.querySelectorAll('.opt')) el.setAttribute('aria-selected', String(el.id === `${listId}-${active}`));
    const el = pop.querySelector(`#${listId}-${active}`);
    el?.scrollIntoView({ block: 'nearest' });
    input.setAttribute('aria-activedescendant', `${listId}-${active}`);
  }
  input.addEventListener('focus', () => { filtering = false; open(); });
  input.addEventListener('click', () => { if (!pop) { filtering = false; open(); } });
  input.addEventListener('input', () => { filtering = true; active = -1; if (!pop) open(); else render(); });
  input.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown') { e.preventDefault(); if (!pop) open(); move(1); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); if (pop) move(-1); }
    else if (e.key === 'Enter') { if (pop && active >= 0) { e.preventDefault(); pick(active); } else close(); }
    else if (e.key === 'Escape') { if (pop) { e.preventDefault(); e.stopPropagation(); close(); } }
    else if (e.key === 'Tab') close();
  });
  input.addEventListener('blur', close);
  return { refresh: render, close };
}

/* ─── Inputs ─── */

/** Range fill: highlights from zero (or the minimum) to the value. */
function setRangeFill(el) {
  const min = el.min === '' ? 0 : Number(el.min);
  const max = el.max === '' ? 100 : Number(el.max);
  const span = max - min || 1;
  const p = ((Number(el.value) - min) / span) * 100;
  const z = ((clamp(0, min, max) - min) / span) * 100;
  el.style.setProperty('--a', `${Math.min(p, z)}%`);
  el.style.setProperty('--b', `${Math.max(p, z)}%`);
}
document.addEventListener('input', (e) => {
  if (e.target instanceof HTMLInputElement && e.target.type === 'range') setRangeFill(e.target);
}, true);

function autoStep(min, max) {
  const span = Math.abs(max - min);
  if (span <= 5) return 0.01;
  if (span <= 50) return 0.1;
  return 1;
}

/**
 * A plain field for a number, typed as text so that a comma for decimals is
 * read and not dropped (lib/number.js readNumber): while what is typed reads two
 * ways ("1,500"), a note after `after` (else the field) says how it is read.
 * Up and Down step by `step`. `read()` gives the number typed (null when empty,
 * NaN when it is none).
 * @param {Record<string, any>} attrs
 * @param {{ unit?: string, step?: number | string, min?: number, max?: number, after?: () => Element, onStep?: (v: number) => void }} [opts]
 */
export function typedNumber(attrs, { unit = '', step, min, max, after, onStep } = {}) {
  const mode = (min ?? -1) >= 0 ? (Number(step) >= 1 && Number.isInteger(Number(step)) ? 'numeric' : 'decimal') : 'text';
  const input = h('input', { ...attrs, type: 'text', role: 'spinbutton', inputmode: mode, autocomplete: 'off', spellcheck: 'false', 'data-number': '', 'aria-valuemin': min, 'aria-valuemax': max });
  /** @type {HTMLElement | null} */
  let note = null;
  const hint = () => {
    const text = document.activeElement === input ? readAsText(input.value, unit) : '';
    if (!text) { note?.remove(); note = null; input.removeAttribute('aria-describedby'); return; }
    note ??= h('span', { class: 'num-read', role: 'status', id: uid('num-read') });
    note.textContent = text;
    if (!note.isConnected) (after?.() ?? input).after(note);
    input.setAttribute('aria-describedby', note.id);
  };
  input.addEventListener('input', hint);
  input.addEventListener('change', () => { note?.remove(); note = null; input.removeAttribute('aria-describedby'); });
  input.addEventListener('keydown', (e) => {
    const dir = { ArrowUp: 1, ArrowDown: -1 }[e.key];
    if (!dir || !onStep || input.disabled || e.altKey || e.ctrlKey || e.metaKey) return;
    e.preventDefault();
    const now = readTyped(input.value, unit);
    const by = Number(step) > 0 ? Number(step) : 1;
    onStep(stepNumber(now != null && Number.isFinite(now) ? now : min ?? 0, dir, { step: by, min, max }));
  });
  return Object.assign(input, { read: () => readTyped(input.value, unit) });
}

/**
 * A fader (range input) with a precise number field.
 * percent: shows 0..1 as 0..100 %.
 */
export function fader({ value, min = 0, max = 1, step, percent = false, unit = '', label = '', onInput, onCommit, disabled, cls }) {
  const scale = percent ? 100 : 1;
  step = step || (percent ? 0.01 : autoStep(min, max));
  const numStep = percent ? 1 : step;
  const d = decimalsFor(numStep);
  const v0 = clamp(num(value, min), min, max);
  const range = h('input', { type: 'range', min, max, step, value: v0, disabled, 'aria-label': label });
  holdFingerInput(range);
  /** @type {HTMLElement} */
  let wrap;
  const field = typedNumber({
    class: 'num', value: fmtNum(v0 * scale, d), disabled, 'aria-label': percent ? tr('inPercent', { label }) : unit ? tr('inUnit', { label, unit }) : label,
  }, { unit: percent ? '%' : unit, step: numStep, min: min * scale, max: max * scale, after: () => wrap, onStep: (v) => { field.value = fmtNum(v, d); field.dispatchEvent(new Event('change')); } });
  wrap = h('span', { class: 'num-wrap' }, field, percent || unit ? h('span', { class: 'unit', 'aria-hidden': 'true' }, percent ? '%' : unit) : null);
  const el = h('div', { class: ['fader', cls] }, range, wrap);
  setRangeFill(range);
  range.addEventListener('input', () => {
    const v = Number(range.value);
    field.value = fmtNum(v * scale, d);
    onInput?.(v);
  });
  range.addEventListener('change', () => onCommit?.(Number(range.value)));
  field.addEventListener('change', () => {
    const n = field.read();
    let v = (n ?? NaN) / scale;
    if (!Number.isFinite(v)) { field.value = fmtNum(Number(range.value) * scale, d); return; }
    v = clamp(v, min, max);
    range.value = v;
    field.value = fmtNum(v * scale, d);
    setRangeFill(range);
    onInput?.(v);
    onCommit?.(v);
  });
  return {
    el, range, field,
    get value() { return Number(range.value); },
    set(v) {
      const c = clamp(num(v, min), min, max);
      range.value = c;
      field.value = fmtNum(c * scale, d);
      setRangeFill(range);
    },
    active: () => document.activeElement === range || document.activeElement === field,
  };
}

export function switchInput({ checked, onChange, label, disabled, id }) {
  const input = h('input', { type: 'checkbox', class: 'switch', role: 'switch', checked: !!checked, disabled, id, 'aria-label': label });
  input.addEventListener('change', () => onChange?.(input.checked, input));
  return input;
}

/**
 * Radio buttons drawn as a segmented control. Options: {value, label, title, icon, disabled}.
 * The returned element has set(value) to change the checked segment without events.
 */
export function segmented({ options, value, onChange, label, name = uid('seg'), cls }) {
  const wrap = h('div', { class: ['seg', cls], role: 'radiogroup', 'aria-label': label });
  for (const o of options) {
    const input = h('input', { type: 'radio', name, value: String(o.value), checked: String(o.value) === String(value), disabled: o.disabled });
    input.addEventListener('change', () => { if (input.checked) onChange(o.value); });
    wrap.append(h('label', { title: o.title }, input, h('span', {}, o.icon ? icon(o.icon) : null, h('span', { class: 'seg-text' }, o.label))));
  }
  wrap.set = (v) => { for (const r of wrap.querySelectorAll('input')) r.checked = r.value === String(v); };
  return wrap;
}

/**
 * A dropdown list. A choice made with the mouse counts at once; arrow-key
 * steps through the closed list count on Enter, on leaving it, or `settle` ms
 * after the last step (null: only Enter or leaving). See onSelectCommit.
 */
export function selectInput({ options, value, onChange, label, cls, settle = 300 }) {
  const sel = h('select', { 'aria-label': label, class: cls });
  let found = false;
  for (const o of options) {
    const opt = typeof o === 'object' ? o : { value: o, label: humanize(o) };
    const isSel = String(opt.value) === String(value);
    found ||= isSel;
    sel.append(h('option', { value: String(opt.value), selected: isSel, disabled: opt.disabled }, opt.label));
  }
  if (!found && value != null && value !== '') sel.append(h('option', { value: String(value), selected: true }, tr('unknown', { value })));
  onSelectCommit(sel, onChange, { settle });
  return sel;
}

/**
 * Calls commit(value) when a choice in `sel` counts (lib/select-commit.js):
 * WebView2 fires `change` at every arrow-key step through a closed list, so
 * those steps wait for Enter, leaving the list, or `settle` ms after the last
 * one (null: only Enter or leaving). Escape puts the last choice back. The
 * list wears `.pending` while a step waits.
 * @param {HTMLSelectElement} sel
 * @param {(value: string) => void} commit
 * @param {{settle?: number | null}} [opts]
 */
export function onSelectCommit(sel, commit, { settle = null } = {}) {
  const c = selectCommit();
  let timer = 0;
  /** @param {import('./lib/select-commit.js').SelectStep} step */
  const act = (step) => {
    clearTimeout(timer);
    timer = 0;
    sel.classList.toggle('pending', c.pending);
    if (step === 'commit') commit(sel.value);
    else if (step === 'revert') sel.value = c.before;
    else if (step === 'wait' && settle != null) timer = setTimeout(() => act(c.settled()), settle);
  };
  sel.addEventListener('pointerdown', () => c.pointer());
  sel.addEventListener('keydown', (e) => {
    const step = c.key(e.key, { alt: e.altKey, ctrl: e.ctrlKey, meta: e.metaKey }, sel.value);
    if (!step) return;
    // Enter would also open the list, Escape also close the panel or dialog around it.
    e.preventDefault();
    e.stopPropagation();
    act(step);
  });
  sel.addEventListener('change', () => act(c.change()));
  sel.addEventListener('blur', () => act(c.blur()));
}

/** Colour picker plus hex field. compact: just the swatch. */
export function colorField(value, onChange, { label = tr('colour'), compact = false } = {}) {
  let cur = normHex(value) || '#ffffff';
  const picker = h('input', { type: 'color', value: cur, 'aria-label': label, title: compact ? cur : null });
  const hex = compact ? null : h('input', { type: 'text', class: 'hex', value: cur, maxlength: 7, spellcheck: 'false', autocomplete: 'off', 'aria-label': tr('hexCode', { label }) });
  picker.addEventListener('input', () => {
    cur = picker.value;
    if (hex) { hex.value = cur; hex.classList.remove('invalid'); }
    picker.title = compact ? cur : '';
    onChange(cur);
  });
  hex?.addEventListener('input', () => {
    const v = normHex(hex.value, false);
    hex.classList.toggle('invalid', !v && hex.value.length >= 6);
    if (v && v !== cur) { cur = v; picker.value = v; onChange(v); }
  });
  hex?.addEventListener('change', () => {
    const v = normHex(hex.value);
    if (v && v !== cur) { cur = v; picker.value = v; onChange(v); }
    hex.value = cur;
    hex.classList.remove('invalid');
  });
  return h('span', { class: 'color' }, picker, hex);
}

/**
 * A number field: typed with a point or a comma for decimals, kept in `min` and
 * `max` (and rounded with `int`) when it counts; text that is no number puts the
 * value back.
 */
export function numberInput({ value, min, max, step = 'any', onChange, label, placeholder, nullable = false, int = false, cls, width }) {
  let cur = value;
  const lo = min == null || min === '' ? undefined : Number(min);
  const hi = max == null || max === '' ? undefined : Number(max);
  const shown = (/** @type {unknown} */ v) => (typeof v === 'number' ? fmtNum(v, 6) : String(v ?? ''));
  const input = typedNumber({ value: shown(value), placeholder, 'aria-label': label, class: cls, style: width ? { width } : null },
    { step, min: lo, max: hi, onStep: (v) => { input.value = shown(v); input.dispatchEvent(new Event('change')); } });
  input.addEventListener('change', () => {
    const n = input.read();
    if (n == null && nullable) { cur = null; onChange(null); return; }
    if (n == null || !Number.isFinite(n)) { input.value = shown(cur); return; }
    let v = n;
    if (lo != null) v = Math.max(lo, v);
    if (hi != null) v = Math.min(hi, v);
    if (int) v = Math.round(v);
    input.value = shown(v);
    cur = v;
    onChange(v);
  });
  return input;
}

/** A text field. `hide`: blurred until a click (`<cd-input private>`), always (`true`) or while something in it is private ("parts"). */
export function textInput({ value, onChange, label, placeholder, nullable = false, live = false, cls, maxlength, hide = undefined }) {
  const input = hide ? h('cd-input', { private: hide, value: value ?? '', placeholder, label, 'hide-label': true, class: cls, maxlength })
    : h('input', { type: 'text', value: value ?? '', placeholder, 'aria-label': label, class: cls, maxlength, spellcheck: 'false', autocomplete: 'off' });
  const fire = () => onChange(nullable && input.value.trim() === '' ? null : input.value);
  input.addEventListener(live ? 'input' : 'change', fire);
  return input;
}

/** "All devices" or a chosen subset. value: null or an array of ids. */
export function deviceFilter({ value, devices, onChange, label = tr('devices'), allLabel = tr('allDevices'), someLabel = tr('onlySome') }) {
  return subsetFilter({
    value, onChange, label, allLabel, someLabel,
    items: devices.map((d) => ({ id: d.id, name: d.name, note: d.linked === false ? tr('ownEffects') : null })),
    missing: (id) => tr('notConnected', { id: maskPrivate(String(id)) }),
    warnText: tr('noDevice'),
    emptyText: tr('noDevices'),
  });
}

/** "All zones" of a device or a chosen subset. value: null or an array of zone indices. */
export function zoneFilter({ value, zones, onChange }) {
  return subsetFilter({
    value, onChange, label: tr('zones'), allLabel: tr('allZones'), someLabel: tr('onlySome'),
    items: (zones || []).map((z, i) => ({ id: i, name: zoneName(z.name) || tr('zone', { n: i + 1 }), note: tr('leds', { n: num(z.led_count) }) })),
    missing: (i) => tr('zoneGone', { n: Number(i) + 1 }),
    warnText: tr('noZone'),
    emptyText: tr('noZones'),
  });
}

/** "All" or a chosen subset of items, as a segmented control plus chips. */
function subsetFilter({ value, items, onChange, label, allLabel, someLabel, missing, warnText, emptyText }) {
  let cur = Array.isArray(value) ? [...value] : null;
  const chips = h('div', { class: 'chips' });
  const warn = h('p', { class: 'help warn-text' }, warnText);
  const renderChips = () => {
    fill(chips);
    chips.hidden = !cur;
    warn.hidden = !cur || cur.length > 0;
    if (!cur) return;
    const known = new Set(items.map((d) => d.id));
    const list = [...items.map((d) => ({ ...d, gone: false })),
      ...cur.filter((id) => !known.has(id)).map((id) => ({ id, name: missing(id), gone: true }))];
    for (const d of list) {
      const input = h('input', { type: 'checkbox', checked: cur.includes(d.id) });
      input.addEventListener('change', () => {
        cur = input.checked ? [...cur, d.id] : cur.filter((x) => x !== d.id);
        warn.hidden = cur.length > 0;
        onChange([...cur]);
      });
      chips.append(h('label', { class: ['chip', d.gone && 'gone'] }, input, h('span', {}, d.name), d.note ? h('small', {}, d.note) : null));
    }
    if (!list.length) chips.append(h('span', { class: 'help' }, emptyText));
  };
  const seg = segmented({
    label,
    options: [{ value: 'all', label: allLabel }, { value: 'some', label: someLabel }],
    value: cur ? 'some' : 'all',
    onChange: (v) => {
      cur = v === 'all' ? null : (cur || []);
      renderChips();
      onChange(cur ? [...cur] : null);
    },
  });
  renderChips();
  return h('div', { class: 'stack' }, seg, chips, warn);
}

export function badge(text, kind = '', opts = {}) {
  return h('span', { class: ['badge', kind, opts.plain && 'plain'], title: opts.title }, text);
}

/** A message in the flow; what is private in it (an address, a user name) is blurred. */
export function note(content, kind = '', iconName) {
  return hidePrivate(h('div', { class: ['note', kind] }, icon(iconName || (kind === 'bad' || kind === 'warn' ? 'warn' : kind === 'ok' ? 'check' : 'info')), h('div', { class: 'note-body' }, content)));
}

export function needsNewer(what) {
  return note(tr('needsNewer', { what }), '', 'info');
}

export function emptyState(title, text, action) {
  return h('div', { class: 'empty' }, h('p', { class: 'empty-title' }, title), text ? hidePrivate(h('p', { class: 'empty-text' }, text)) : null, action || null);
}

/**
 * A page's header (shell/header.js): the title, a line under it, actions, and
 * under them `extra` (the page's tabs). `crumbs` ([{ label, href }]) are the
 * pages above this one. `el` goes in the page, where it shows nothing: while it
 * is in the page and not hidden, the shell's page header shows all this.
 * `actionsEl` holds the actions (to change them later), `titleEl` what follows
 * the title in its heading (a state's badge), and setTitle() and setSub() change
 * the title and the line.
 * @param {string} title
 * @param {string} [sub]
 * @param {Node[] | Node} [actions]
 * @param {{ crumbs?: { label: string, href: string }[] | null, extra?: Node | null }} [opts]
 */
export function pageHead(title, sub, actions = [], { crumbs = null, extra = null } = {}) {
  const subEl = h('p', { class: 'shell-description' }, sub || '');
  subEl.hidden = !sub;
  const actionsEl = h('div', { class: 'page-actions' }, actions);
  const titleEl = h('span', { class: 'shell-title-status' });
  const el = /** @type {import('./shell/header.js').CdHeadClaim} */ (document.createElement('cd-head-claim'));
  el.spec = { title, status: titleEl, description: subEl, actions: actionsEl, tabs: extra ?? undefined, crumbs: crumbs ? crumbs.map((c) => ({ label: c.label, href: c.href })) : undefined };
  return {
    el,
    actionsEl,
    titleEl,
    setSub(/** @type {string} */ t) { subEl.textContent = t || ''; subEl.hidden = !t; },
    setTitle(/** @type {string} */ t) { el.update({ title: t }); },
  };
}

/**
 * The row under a tabbed page's tabs: the tab's own line of text and its tools.
 * Tabbed pages keep one header for every tab (same title, line and tabs, no tools),
 * so switching tabs moves nothing; what differs between tabs goes here.
 */
export function tabTools(text, actions = []) {
  const textEl = h('p', { class: 'tab-tools-text' }, text || '');
  const el = h('div', { class: 'tab-tools' }, textEl, h('div', { class: 'tab-tools-actions' }, actions));
  return { el, setText(t) { textEl.textContent = t || ''; } };
}

/**
 * A small floating panel anchored to `anchor`. From inside a dialog or a kit
 * popover it goes into that one, which is drawn over the rest of the page (and a
 * dialog makes it inert). It takes the focus (its first control,
 * else itself, so screen readers read it), keeps Tab inside, and closes on Escape or
 * a click outside; the focus then goes back to the anchor.
 * @param {HTMLElement} anchor
 * @param {Node | Node[]} content
 * @param {{ align?: string, cls?: string, label?: string, onClose?: () => void }} [opts]
 */
export function openPopover(anchor, content, { align = 'start', cls, label, onClose } = {}) {
  if (anchor.getAttribute('aria-expanded') === 'true') { closePopups(); return null; }
  closePopups();
  const pop = h('div', { class: ['pop', 'popover', cls], role: 'dialog', 'aria-label': label || null, id: uid('pop'), tabindex: '-1' }, content);
  mountPop(pop, anchor);
  placePop(pop, anchor, align);
  const life = new AbortController();
  const onKey = (e) => { if (e.key === 'Escape') { e.preventDefault(); close(); anchor.focus(); } };
  const onDown = (e) => { if (!pop.contains(e.target) && !anchor.contains(e.target)) close(); };
  pop.addEventListener('keydown', onKey);
  trapFocus(pop, life.signal);
  document.addEventListener('pointerdown', onDown, true);
  window.addEventListener('resize', close);
  anchor.setAttribute('aria-expanded', 'true');
  anchor.setAttribute('aria-controls', pop.id);
  (tabbables(pop)[0] || pop).focus({ preventScroll: true });
  function close() {
    if (!popups.has(close)) return;
    popups.delete(close);
    const hadFocus = pop.contains(document.activeElement);
    life.abort();
    pop.remove();
    document.removeEventListener('pointerdown', onDown, true);
    window.removeEventListener('resize', close);
    anchor.setAttribute('aria-expanded', 'false');
    anchor.removeAttribute('aria-controls');
    if (hadFocus && anchor.isConnected) anchor.focus({ preventScroll: true });
    onClose?.();
  }
  popups.add(close);
  return { pop, close, place: () => placePop(pop, anchor, align) };
}

/**
 * A "?" button (as <cd-help>'s) that shows longer help in a popover (help text stays out of the flow).
 * The popover takes the focus and is described by the text, so screen readers read
 * it; Escape brings the focus back.
 */
export function infoTip(text, label = tr('moreInfo')) {
  const b = h('button', { type: 'button', class: 'help-btn info-tip', 'aria-label': label, 'aria-expanded': 'false', 'aria-haspopup': 'dialog', title: label }, '?');
  b.addEventListener('click', () => {
    const body = h('div', { class: 'tip-body', id: uid('tip') }, Array.isArray(text) ? text.map((t) => h('p', {}, t)) : h('p', {}, text));
    openPopover(b, body, { cls: 'tip', label })?.pop.setAttribute('aria-describedby', body.id);
  });
  return b;
}

export function panel(title, { tools = [], hint, cls, body = [] } = {}) {
  const bodyEl = h('div', { class: 'panel-body' }, body);
  const el = h('section', { class: ['panel', cls] },
    h('div', { class: 'panel-head' }, h('h2', {}, title), hint ? h('span', { class: 'hint' }, hint) : null, tools.length ? h('div', { class: 'tools' }, tools) : null),
    bodyEl);
  return { el, body: bodyEl };
}

export async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const ta = h('textarea', { value: text, style: 'position:fixed;left:-9999px;opacity:0' });
    document.body.append(ta);
    ta.select();
    let ok;
    try { ok = document.execCommand('copy'); } catch { ok = false; }
    ta.remove();
    return ok;
  }
}

export function copyBtn(getText, label = tr('copy'), what = tr('copied')) {
  const b = btn(label, async () => {
    const ok = await copyText(typeof getText === 'function' ? getText() : getText);
    const span = b.querySelector('span');
    span.textContent = ok ? tr('copied') : tr('copyFailed');
    if (ok) toast(what, { kind: 'ok', timeout: 1600 });
    setTimeout(() => { span.textContent = label; }, 1400);
  }, { sm: true, icon: 'copy' });
  return b;
}

/** Re-runs fn every `ms` while the tab is visible, until `signal` aborts. */
export function poll(fn, ms, signal) {
  let timer = 0;
  let running = false;
  const tick = async () => {
    timer = 0;
    if (signal.aborted || document.hidden) return;
    running = true;
    try { await fn(); } catch { /* the callback reports its own errors */ }
    running = false;
    if (!signal.aborted && !document.hidden) timer = setTimeout(tick, ms);
  };
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden && !timer && !running) tick();
  }, { signal });
  signal.addEventListener('abort', () => clearTimeout(timer));
  tick();
  return { now() { clearTimeout(timer); timer = 0; if (!running) tick(); } };
}

/**
 * A label and a control in a two-column form. Short help sits under the control;
 * longer help goes behind a "?" next to the label.
 */
export function formRow(label, control, help) {
  const isField = control instanceof HTMLInputElement || control instanceof HTMLSelectElement || control instanceof HTMLTextAreaElement;
  const long = typeof help === 'string' && help.length > 72;
  const tip = long ? infoTip(help, typeof label === 'string' ? tr('about', { label }) : tr('aboutSetting')) : null;
  // The "?" stays with the label's last word, so a wrapped label never leaves it alone on a line.
  const text = (inner) => {
    if (!tip || typeof label !== 'string' || !label.includes(' ')) return [inner(label), tip];
    const at = label.lastIndexOf(' ');
    return [inner(label.slice(0, at + 1)), h('span', { class: 'lab-last' }, inner(label.slice(at + 1)), tip)];
  };
  let lab;
  if (isField) {
    if (!control.id) control.id = uid('f');
    lab = h('div', { class: 'lab' }, h('label', { for: control.id }, ...text((t) => t)));
  } else {
    lab = h('div', { class: 'lab' }, ...text((t) => h('span', {}, t)));
    if (control instanceof HTMLElement && !control.getAttribute('aria-label')) {
      if (!control.getAttribute('role')) control.setAttribute('role', 'group');
      control.setAttribute('aria-label', typeof label === 'string' ? label : '');
    }
  }
  return [lab, h('div', { class: 'ctl' }, control, help && !long ? h('p', { class: 'help' }, help) : null)];
}

/** {@link formRow} as a row of a <cd-form>, for controls built with h(). */
export const kitRow = (label, control, help) => h('div', { layout: 'row' }, ...formRow(label, control, help));

/**
 * The window of "Import from other programs": where else to look, what was
 * found (`list`, filled by the caller), and "Import selected". What keeps the
 * import from going ahead goes to `status`, beside the buttons.
 * @param {{ title: string, folder: { label: string, input: HTMLElement, look: HTMLButtonElement, help: string },
 *   options?: HTMLElement | null, top?: HTMLElement | null, list: HTMLElement, close: string, confirm: string,
 *   busyText: string, onImport: () => Promise<void>, disabled: boolean }} o
 * @returns {{ status: HTMLElement }}
 */
export function importWindow({ title, folder, options = null, top = null, list, close, confirm, busyText, onImport, disabled }) {
  const status = h('div', { class: 'imp-status left', 'aria-live': 'polite', dataset: { role: 'import-status' } });
  const go = btn(confirm, () => busy(go, onImport, busyText), { primary: true, disabled });
  go.dataset.role = 'import-selected';
  folder.input.setAttribute('autofocus', '');
  const d = kitDialog({
    heading: title,
    wide: true,
    tall: true,
    body: h('div', { class: 'imp' },
      h('cd-form', {}, kitRow(folder.label, h('div', { class: 'imp-folder' }, folder.input, folder.look), folder.help), options ? kitRow('', options) : null),
      top, list),
    footer: [status, btn(close, () => d.close()), go],
  });
  return { status };
}

/** Shows a saver's state in a .save-state element. */
export function saveStateText(el, state) {
  el.className = `save-state ${state === 'saved' ? 'ok' : state === 'error' ? 'bad' : ''}`;
  fill(el, state === 'saved' ? icon('check') : state === 'error' ? icon('warn') : '',
    { pending: tr('unsavedChanges'), saving: tr('saving'), saved: tr('saved'), error: tr('notSaved') }[state] || '');
}
