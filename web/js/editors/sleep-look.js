// @ts-check
// What a device shows while the PC sleeps or is off: as it is, off, dimmed, or one
// of its own effects (`sleep` in the device's view, `PUT /api/devices/{id}/sleep`).

import { optionText, sleepNote } from '../lib/device-words.js';
import { clamp, enc, isObj, num } from '../lib/util.js';
import { api, h, icon, reportError, toast } from '../core.js';
import { fader, infoTip } from '../ui.js';
import { onThisPc, thisPcOnly } from '../shell.js';
import { messages } from '../lib/i18n.js';

const tr = messages('devices.sleep', {
  'tip.when': 'Candela sends it just before the PC sleeps, hibernates or shuts down, and when you sign out. When the PC wakes, your lighting comes back.',
  'tip.keep': 'As it is: the last colours stay while the PC sleeps; shutting down hands it back as usual.',
  'tip.power': 'A device shows it as long as it has power. Many PCs turn the power of fans, hubs and graphics cards off while they sleep or are off; the keyboard, the mouse and the motherboard often keep theirs, as the BIOS sets it.',
  'say.off': 'Its lights turn off just before the PC sleeps or shuts down.',
  'say.dim': 'Its last colours at {level} %, just before the PC sleeps or shuts down.',
  'say.stored': 'Saved in the device now, once; it switches to it before each sleep.',
  'say.effect': '{effect} while the PC sleeps or is off, played by the device itself.',
  'say.keep': 'The last colours stay while the PC sleeps; shutting down hands it back as usual.',
  keep: 'As it is',
  off: 'Off',
  dim: 'Dimmed',
  stored: '{effect} (saved in it)',
  noChoice: 'Nothing to choose for this device.',
  label: '{name} while the PC sleeps or is off',
  dimLabel: '{name} dimmed to, while the PC sleeps or is off',
  dimTo: 'Dim to',
  setDim: 'dimmed to {level} %',
  setKeep: 'as it is',
  set: '{name} while the PC sleeps or is off: {what}',
  setFailed: 'Couldn’t change what {name} shows while the PC sleeps',
  windowsOnly: 'Windows only for now.',
  onlyHere: 'Can only be changed on the PC Candela runs on.',
  title: 'While the PC sleeps or is off',
  'tip.unsupported': 'This system doesn’t tell Candela when the PC sleeps or shuts down.',
  ownEffect: 'Its own effect',
  setOff: 'off',
});

const tip = () => [
  tr('tip.when'),
  tr('tip.keep'),
  tr('tip.power'),
];

/** The look a choice in the list stands for (`effect:<id>` for an effect). */
function lookOf(value, level) {
  if (value.startsWith('effect:')) return { look: 'effect', effect: value.slice(7) };
  return value === 'dim' ? { look: 'dim', level } : { look: value };
}

function valueOf(look) {
  return look.look === 'effect' ? `effect:${look.effect}` : String(look.look || 'keep');
}

/**
 * The settings card for a device's look while the PC sleeps or is off, or nothing
 * for a service that doesn't have it.
 * @param {any} d the device's view
 * @returns {HTMLElement[]}
 */
export function sleepLookRows(d) {
  const sleep = isObj(d.sleep) ? d.sleep : null;
  if (!sleep) return [];
  const choices = isObj(sleep.choices) ? sleep.choices : {};
  const effects = (Array.isArray(choices.effects) ? choices.effects : []).filter((e) => isObj(e) && e.id);
  let look = isObj(sleep.look) && sleep.look.look ? { ...sleep.look } : { look: 'keep' };
  let level = clamp(Math.round(num(look.level, 20)), 1, 100);
  const effectOf = (l) => (l.look === 'effect' ? effects.find((e) => e.id === l.effect) : null);

  /** What the chosen look does, in a few words. */
  function say(l) {
    switch (l.look) {
      case 'off': return tr('say.off');
      case 'dim': return tr('say.dim', { level: l.level });
      case 'effect': return effectOf(l)?.stored
        ? tr('say.stored')
        : tr('say.effect', { effect: optionText(effectOf(l)?.label) || tr('ownEffect') });
      default: return tr('say.keep');
    }
  }

  const options = [{ value: 'keep', label: tr('keep') }];
  if (choices.off_and_dim) options.push({ value: 'off', label: tr('off') }, { value: 'dim', label: tr('dim') });
  for (const e of effects) options.push({ value: `effect:${e.id}`, label: e.stored ? tr('stored', { effect: optionText(e.label) }) : optionText(e.label) });
  const only = options.length === 1;
  // A line for what the chosen look does; none for As it is (the select says it, the "?" the rest).
  const desc = h('span', { class: 'set-desc', hidden: !only && look.look === 'keep' }, only ? sleepNote(choices.note) || tr('noChoice') : say(look));
  const extra = !only && choices.note ? h('span', { class: 'set-desc sleep-note' }, sleepNote(choices.note)) : null;

  const sel = h('select', { 'aria-label': tr('label', { name: d.name }), disabled: only });
  for (const o of options) sel.append(h('option', { value: o.value, selected: o.value === valueOf(look) }, o.label));
  const dim = fader(/** @type {any} */ ({
    value: level / 100, min: 0.01, percent: true, label: tr('dimLabel', { name: d.name }),
    onCommit: (v) => {
      const before = level;
      level = clamp(Math.round(v * 100), 1, 100);
      send({ look: 'dim', level }, () => { level = before; dim.set(before / 100); });
    },
  }));
  const dimRow = h('div', { class: 'sleep-level', hidden: look.look !== 'dim' }, h('span', { class: 'muted' }, tr('dimTo')), dim.el);

  async function send(next, revert) {
    sel.disabled = true;
    try {
      const res = await api.put(`/api/devices/${enc(d.id)}/sleep`, next);
      d.sleep = isObj(res?.sleep) ? res.sleep : { ...sleep, look: next };
      look = next;
      desc.textContent = say(look);
      desc.hidden = look.look === 'keep';
      const what = next.look === 'effect' ? optionText(effectOf(next)?.label) || next.effect : next.look === 'dim' ? tr('setDim', { level: next.level }) : next.look === 'off' ? tr('setOff') : tr('setKeep');
      toast(tr('set', { name: d.name, what }), { kind: 'ok', timeout: 2000 });
    } catch (e) {
      reportError(e, tr('setFailed', { name: d.name }));
      revert();
    } finally {
      sel.disabled = only;
    }
  }

  sel.addEventListener('change', () => {
    const before = look;
    const next = lookOf(sel.value, level);
    dimRow.hidden = next.look !== 'dim';
    send(next, () => { sel.value = valueOf(before); dimRow.hidden = before.look !== 'dim'; });
  });

  const ctl = h('div', { class: 'set-ctl sleep-ctl' }, sel, dimRow);
  const lines = [desc, extra];
  if (sleep.supported === false) lines.push(h('span', { class: 'set-desc sleep-note' }, tr('windowsOnly')));
  if (!onThisPc() && !only) lines.push(h('span', { class: 'set-desc sleep-note' }, tr('onlyHere')));
  return [h('div', { class: 'set-row sleep-look', 'data-role': 'sleep-look' },
    h('span', { class: 'set-ico' }, icon('moon')),
    h('div', { class: 'set-text' }, h('span', { class: 'set-title' }, tr('title'), infoTip(sleep.supported === false ? [...tip(), tr('tip.unsupported')] : tip())), ...lines),
    thisPcOnly(ctl))];
}
