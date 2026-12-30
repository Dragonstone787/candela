// @ts-check
// The values a list shows (the tray icon's tooltip, the sensors Home Assistant
// gets): a chip each with its value now and a button to take it out, then a
// list of the values there are, to add one. The choices are `sensors` of
// `GET /api/quick/sensors`.

import { html, nothing } from '../../base/lit.js';
import { choiceGroups, choiceLabel, withName } from '../../lib/quick.js';
import '../../kit/select.js';
import '../../kit/button.js';
import { servedValue } from '../../lib/format.js';
import { messages } from '../../lib/i18n.js';
import { partName } from '../../lib/reading-names.js';

const t = messages('settings.values', {
  none: 'None',
  add: 'Add a value…',
  atMost: 'At most {n}',
  noValues: 'No values yet',
  addTo: 'Add a value to the {what}',
  takeOut: 'Take {name} out of the {what}',
  list: 'Values in the {what}',
});

/** @typedef {import('../../lib/quick.js').Choice} Choice */

/**
 * The options of a list of values, in their groups ("Common" first), with
 * their values now; `skip` are left out.
 * @param {Choice[]} choices @param {string[]} [skip]
 */
export const valueOptions = (choices, skip = []) => choiceGroups(choices).flatMap(([group, items]) => items
  .filter((c) => !skip.includes(c.name))
  .map((c) => ({ value: c.name, label: `${choiceLabel(choices, c.name)}${c.text ? `: ${servedValue(c.text)}` : ''}`, group: partName(group) })));

/**
 * @param {object} o
 * @param {string[]} o.names  The values chosen, in order.
 * @param {Choice[]} o.choices
 * @param {number} o.max
 * @param {string} o.what  "tooltip", for the labels.
 * @param {boolean} [o.disabled]
 * @param {(names: string[]) => void} o.onChange
 */
export function valuePicker({ names, choices, max, what, disabled = false, onChange }) {
  const now = (/** @type {string} */ n) => servedValue(choices.find((c) => c?.name === n)?.text || '');
  const full = names.length >= max;
  const options = [
    { value: '', label: full ? t('atMost', { n: max }) : choices.length ? t('add') : t('noValues') },
    ...valueOptions(choices, names),
  ];
  return html`<div class="settings-values">
    ${names.length
      ? html`<ul class="settings-chips" aria-label=${t('list', { what })}>${names.map((n) => html`<li class="settings-chip">
          <span>${choiceLabel(choices, n)}</span>${now(n) ? html`<small class="settings-chip-value">${now(n)}</small>` : nothing}
          <cd-button small ghost icon-only icon="x" label=${t('takeOut', { name: choiceLabel(choices, n), what })} ?disabled=${disabled}
            @click=${() => onChange(names.filter((m) => m !== n))}></cd-button></li>`)}</ul>`
      : html`<p class="settings-muted">${t('none')}</p>`}
    <cd-select small label=${t('addTo', { what })} hide-label settle="-1" .options=${options} .value=${''}
      ?disabled=${disabled || full || !choices.length}
      @change=${(/** @type {Event} */ e) => {
        const sel = /** @type {any} */ (e.currentTarget);
        const v = String(sel.value || '');
        sel.value = '';
        if (v) onChange(withName(names, v, max));
      }}></cd-select>
  </div>`;
}
