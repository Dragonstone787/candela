// Option rows: driver options, built-in lighting and setup choices of a device.

import { debounce, num } from '../lib/util.js';
import { fmtNum } from '../lib/format.js';
import { normHex } from '../lib/color.js';
import { h, icon, iconBtn, loadLayout, reportError } from '../core.js';
import { colorField, fader, infoTip, segmented, selectInput, switchInput } from '../ui.js';
import { patchDevice } from '../data.js';
import { countControl } from '../lib/devices.js';
import { optionName, optionText } from '../lib/device-words.js';
import { messages } from '../lib/i18n.js';
import '../kit/number.js';

const t = messages('shell.options', {
  unknown: 'Unknown',
  on: 'on',
  off: 'off',
  reset: 'Reset {name} to the default ({value})',
  later: 'Saved, not sent yet: {why}',
  failed: 'Not applied: {why}',
  about: 'About {name}',
  notChanged: 'Couldn\'t change {name}',
  colours: 'Colours',
});

/* ─── Option rows (driver options, built-in lighting, setup) ─── */

function optionValueText(o, v) {
  if (o.type === 'bool') return v ? t('on') : t('off');
  if (o.type === 'number' && typeof v === 'number') return `${fmtNum(v, 3)}${o.unit ? ` ${optionText(o.unit)}` : ''}`;
  return typeof v === 'string' ? optionText(v) : JSON.stringify(v);
}

/**
 * One option: its control, a reset button when changed, help in an ⓘ popover.
 * cards: shown as a settings card row. compact: label left, control right.
 * setup: a device's setup beside its drawing (the LED layout tab): a whole
 * number of a few values is a row of buttons, of a dozen or so a stepper
 * (lib/devices.js countControl), and the ⓘ sits by the label.
 */
function optionRow(d, o, onZonesChanged, patch = patchDevice, { cards = false, setup = false } = {}) {
  const err = h('p', { class: 'field-error', hidden: true, 'aria-live': 'polite' });
  const isDefault = () => JSON.stringify(o.value) === JSON.stringify(o.default);
  let setControl = () => {};
  const label = optionName(o);
  const help = o.help ? optionText(o.help) : '';
  const unit = o.unit ? optionText(o.unit) : '';
  const resetBtn = iconBtn('reset', t('reset', { name: label, value: optionValueText(o, o.default) }), () => send(null));
  const syncDefault = () => { resetBtn.hidden = isDefault(); };

  async function send(value) {
    err.hidden = true;
    err.classList.remove('field-note');
    try {
      const res = await patch(d.id, { options: { [o.key]: value } });
      const updated = Array.isArray(res?.options) ? res.options.find((x) => x.key === o.key) : null;
      o.value = updated ? updated.value : value === null ? o.default : value;
      setControl(o.value);
      // Saved, but the device couldn't take it now (a headset that is off): why.
      const later = typeof res?.pending?.[o.key] === 'string' ? res.pending[o.key] : '';
      if (later) {
        err.textContent = t('later', { why: later });
        err.classList.add('field-note');
        err.hidden = false;
      }
      if (res && Array.isArray(res.zones) && JSON.stringify(res.zones) !== JSON.stringify(d.zones)) {
        loadLayout(true).catch(() => {});
        onZonesChanged?.();
      }
    } catch (e) {
      err.textContent = t('failed', { why: e.message });
      err.hidden = false;
      setControl(o.value);
    }
    syncDefault();
  }

  let control;
  const count = setup ? countControl(o) : '';
  if (count === 'count') {
    // A count of a few (fans on a port): its values side by side, one click each.
    const min = num(o.min, 0);
    const values = Array.from({ length: num(o.max, 1) - min + 1 }, (_, k) => min + k);
    const seg = segmented({ options: values.map((v) => ({ value: v, label: String(v) })), value: num(o.value, num(o.default, min)), label, cls: 'sm count-seg', onChange: (v) => send(Number(v)) });
    seg.dataset.role = 'count';
    setControl = (v) => seg.set(num(v, min));
    control = seg;
  } else if (count === 'stepper') {
    const min = num(o.min, 0);
    const nb = /** @type {any} */ (document.createElement('cd-number'));
    Object.assign(nb, { value: num(o.value, num(o.default, min)), min, max: num(o.max, 1), step: 1, unit, label, hideLabel: true });
    nb.dataset.role = 'count';
    nb.addEventListener('change', () => send(nb.value));
    setControl = (v) => { nb.value = num(v, min); };
    control = nb;
  } else if (o.type === 'number') {
    const min = num(o.min, 0), max = num(o.max, 1);
    const f = fader({ value: num(o.value, num(o.default, min)), min, max, step: num(o.step, 0) || undefined, unit, label });
    const sendLater = debounce((v) => send(v), 300);
    // A setting the device keeps itself is written to its memory: send it once, on release.
    if (o.on_device) f.range.addEventListener('change', () => sendLater(f.value));
    else f.range.addEventListener('input', () => sendLater(f.value));
    f.field.addEventListener('change', () => sendLater(f.value));
    setControl = (v) => f.set(num(v, min));
    control = f.el;
  } else if (o.type === 'bool') {
    const sw = switchInput({ checked: !!o.value, label, onChange: (v) => send(v) });
    // Not read from the device and not set yet (null): neither on nor off.
    const unknown = h('span', { class: 'help' }, t('unknown'));
    setControl = (v) => {
      sw.checked = !!v;
      sw.indeterminate = v === null || v === undefined;
      unknown.hidden = !sw.indeterminate;
    };
    setControl(o.value);
    control = [unknown, sw];
  } else if (o.type === 'choice') {
    const list = (Array.isArray(o.options) ? o.options : []).map((x) => ({ value: x, label: optionText(x) }));
    if (list.length >= 2 && list.length <= 5 && list.reduce((n, x) => n + x.label.length, 0) <= 44) {
      const seg = segmented({ options: list, value: o.value, label, onChange: (v) => send(v) });
      setControl = (v) => seg.set(v);
      control = seg;
    } else {
      // Arrow-key steps wait for a pause, like the faders; a setting the device keeps
      // itself is written to its memory, so only Enter or leaving the list sends it.
      const sel = selectInput({ options: list, value: o.value, label, onChange: (v) => send(v), cls: list.length > 8 ? 'long' : null, settle: o.on_device ? null : 300 });
      setControl = (v) => { sel.value = String(v); };
      control = sel;
    }
  } else if (o.type === 'color') {
    // Colour pickers fire continuously while dragging: send the last colour after a pause.
    const sendLater = debounce((v) => send(v), 350);
    let field = colorField(o.value, (v) => sendLater(v), { label, compact: true });
    const wrap = h('span', {}, field);
    setControl = (v) => {
      const hex = normHex(v);
      if (!hex) return;
      const picker = field.querySelector('input[type=color]');
      if (wrap.contains(document.activeElement) || picker?.value === hex) return;
      const next = colorField(hex, (x) => sendLater(x), { label, compact: true });
      field.replaceWith(next);
      field = next;
    };
    control = wrap;
  } else {
    const field = h('textarea', { rows: 2, class: 'json-field', 'aria-label': label }, JSON.stringify(o.value));
    field.addEventListener('change', () => {
      try { send(JSON.parse(field.value)); field.classList.remove('invalid'); } catch { field.classList.add('invalid'); }
    });
    setControl = (v) => { field.value = JSON.stringify(v); };
    control = field;
  }
  syncDefault();
  if (cards) {
    return h('div', { class: 'set-row' },
      h('span', { class: 'set-ico' }, icon('sliders')),
      h('div', { class: 'set-text' }, h('span', { class: 'set-title' }, label, help ? infoTip(help, t('about', { name: label })) : null), err),
      h('div', { class: 'set-ctl' }, control, resetBtn));
  }
  const tip = help ? infoTip(help, t('about', { name: label })) : null;
  return h('div', { class: ['opt-line', (count === 'count' || count === 'stepper') && `count-line ${count}`] },
    h('span', { class: 'lab' }, label, setup ? tip : null),
    h('div', { class: 'ctl' }, control, resetBtn, setup ? null : tip),
    err);
}

/**
 * Options in order. Colour options next to each other that share their help
 * (an AIO's "Effect colour 1" to "4") sit in one row as swatches.
 */
export function optionRows(d, options, onChanged, patch = patchDevice, opts = {}) {
  const out = [];
  const list = Array.isArray(options) ? options : [];
  for (let i = 0; i < list.length;) {
    const o = list[i];
    let j = i + 1;
    if (o.type === 'color') while (j < list.length && list[j].type === 'color' && (list[j].help || '') === (o.help || '')) j++;
    if (j - i >= 2) {
      const group = list.slice(i, j);
      const swatches = group.map((x) => {
        const sendLater = debounce(async (v) => {
          try { const res = await patch(d.id, { options: { [x.key]: v } }); const u = res?.options?.find((y) => y.key === x.key); x.value = u ? u.value : v; } catch (e) { reportError(e, t('notChanged', { name: optionName(x) })); }
        }, 350);
        return colorField(x.value, (v) => sendLater(v), { label: optionName(x), compact: true });
      });
      // ("Effect colour 1" to "4" have the words of "Effect colours".)
      const label = o.label ? optionText(o.label.replace(/\s*\d+$/, 's')) : t('colours');
      const help = o.help ? optionText(o.help) : '';
      if (opts.cards) {
        out.push(h('div', { class: 'set-row' }, h('span', { class: 'set-ico' }, icon('palette')),
          h('div', { class: 'set-text' }, h('span', { class: 'set-title' }, label, help ? infoTip(help) : null)),
          h('div', { class: 'set-ctl swatches' }, swatches)));
      } else {
        out.push(h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, label), h('div', { class: 'ctl swatches' }, swatches, help ? infoTip(help) : null)));
      }
    } else out.push(optionRow(d, o, onChanged, patch, opts));
    i = j;
  }
  return out;
}
