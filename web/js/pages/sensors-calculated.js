// @ts-check
// Monitor's calculated sensors (`#/monitor/calculated` opens their card):
// values Candela works out from other sensors every second (one minus another,
// a sensor plus an offset, an average over time, the highest, lowest or average
// of several). Fan curves, bindings, alerts, the on-screen display and screens
// follow them like any sensor, as `sensor:calc/<id>`. The page shows them as
// readings in its Calculated card; this module has their editor.

import { api, reportError, toast } from '../core.js';
import { html, nothing } from '../base/lit.js';
import { confirmDialog, openDialog } from '../kit/dialog.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/field.js';
import '../kit/form-row.js';
import '../kit/layout.js';
import '../kit/list.js';
import '../kit/select.js';
import '../kit/signal-field.js';
import { enc, isObj } from '../lib/util.js';
import { fmtValue } from '../lib/format.js';
import { CALC_KINDS, calcFormula, calcKind, calcPreview } from '../lib/alerts.js';
import { signalOptions, signalTitle } from '../lib/signals.js';
import { poll } from '../ui.js';
import { onThisPc } from '../shell.js';
import { messages } from '../lib/i18n.js';

const tr = messages('monitor.calculated', {
  seconds: 'seconds',
  itsSignal: 'Its signal is {signal}. Fan curves, bindings and alerts that follow it lose its value while a sensor it needs has none, as when a sensor is lost.',
  about: 'Values worked out from other sensors.',
  example: 'Coolant minus room temperature is the usual one for a water loop: fans that follow it run as fast as the heat needs, whatever the weather.',
  aboutMore: 'Candela works them out every second. Fan curves, bindings, alerts, the on-screen display and screens can follow them like any sensor.',
  loadFailed: 'Couldn’t load the calculated sensors',
  nowIs: 'Now {v}',
  averagedLater: '(its sensor now; averaged once saved)',
  noValueFrom: 'No value now: {name} has none',
  chooseAll: 'No value until every sensor is chosen',
  sensor: 'Sensor',
  minus: 'Minus',
  sensorN: 'Sensor {i}',
  titleValue: '{title}: {value} now',
  valueNow: '{value} now',
  removeSensor: 'Remove sensor {i}',
  addSensor: 'Add a sensor',
  sensors: 'Sensors',
  offset: 'Offset',
  offsetHelp: 'Added to the sensor’s value; a negative number takes it off.',
  over: 'Over',
  overHelp: 'Longer is calmer but follows a change later.',
  name: 'Name',
  nameExample: 'Loop delta-T',
  kind: 'Kind',
  delete: 'Delete',
  cancel: 'Cancel',
  close: 'Close',
  create: 'Create',
  save: 'Save',
  creating: 'Creating…',
  saving: 'Saving…',
  newCalc: 'New calculated sensor',
  theNew: 'the new calculated sensor',
  theChanges: 'the changes to “{name}”',
  made: '“{name}” made: curves, bindings and alerts can follow it as sensor:calc/{id}',
  saved: '“{name}” saved',
  deleteAsk: 'Delete “{name}”?',
  deleteText: 'Fan curves, bindings and alerts that follow it lose its value: a fan curve then runs as it does when a sensor is lost.',
  deleted: '“{name}” deleted',
  deleteFailed: 'Couldn’t delete “{name}”',
});

/** @typedef {import('../editors/signal-browser.js').SignalItem} SignalItem */
/** @typedef {{ values: Record<string, number>, items: SignalItem[] }} Signals */

const TEXT = tr('about');
/** The usual first one, for the "?". */
const EXAMPLE = tr('example');
const HELP = tr('aboutMore');

/** The signals for the pickers and for names: `GET /api/signals` with game names. @returns {Promise<Signals>} */
export async function loadSignals() {
  const [signals, games] = await Promise.all([api.get('/api/signals'), api.get('/api/games').catch(() => null)]);
  return { values: isObj(signals?.signals) ? signals.signals : {}, items: signalOptions(signals, games) };
}

/** A value with its unit: "6.2 °C". @param {unknown} v @param {string} [unit] */
const valueText = (v, unit) => (typeof v === 'number' ? `${fmtValue(v, unit)}${unit ? ` ${unit}` : ''}` : '');

/** The calculated sensors as the service has them, and its limits. @returns {Promise<{ sensors: any[], limits: any }>} */
export async function loadCalculated() {
  const d = await api.get('/api/sensors/calculated');
  return { sensors: Array.isArray(d?.sensors) ? d.sensors.filter(isObj) : [], limits: isObj(d?.limits) ? d.limits : {} };
}

/**
 * Opens the editor of calculated sensor `id`, or of a new one (`null`); `onDone`
 * runs once it is saved or deleted.
 * @param {string | null} id @param {() => void} onDone
 */
export async function editCalculated(id, onDone) {
  let d;
  try { d = await loadCalculated(); } catch (e) { reportError(e, tr('loadFailed')); return; }
  /** @type {Signals} */
  let signals = { values: {}, items: [] };
  try { signals = await loadSignals(); } catch { /* names stay as they are */ }
  const c = id === null ? null : d.sensors.find((x) => x.id === id) ?? null;
  if (id !== null && !c) return;
  calcEditor(c, { signals, limits: d.limits, onDone });
}

/** The words of the Calculated card's "?": what they are, what follows them, the usual first one. */
export const CALC_HELP = [TEXT, HELP, EXAMPLE];

/** The formula of a calculated sensor for people ("Coolant − Room"). @param {any} c @param {Signals} signals */
export const calcText = (c, signals) => calcFormula(c, (/** @type {string} */ s) => signalTitle(signals.items, s));

/**
 * The dialog that makes or changes a calculated sensor (`c` null: a new one).
 * @param {any} c
 * @param {{ signals: Signals, limits: any, onDone: () => void }} opts
 */
function calcEditor(c, { signals, limits, onDone }) {
  const isNew = !c;
  const here = onThisPc();
  const own = c ? `sensor:calc/${c.id}` : null;
  const draft = {
    name: c?.name || '',
    kind: c?.kind || 'difference',
    inputs: /** @type {string[]} */ (Array.isArray(c?.inputs) ? [...c.inputs] : []),
    offset: typeof c?.offset === 'number' ? c.offset : 0,
    window_s: typeof c?.window_s === 'number' ? c.window_s : 30,
  };
  const saved = JSON.stringify(draft);
  const changed = () => JSON.stringify(draft) !== saved;
  let sigs = signals;
  let error = '';
  // Its own value can't be one of its inputs.
  const items = () => sigs.items.filter((it) => it.value !== own);
  const unitOf = (/** @type {string} */ s) => sigs.items.find((it) => it.value === s)?.unit || '';
  const valueOf = (/** @type {string} */ s) => (typeof sigs.values[s] === 'number' ? sigs.values[s] : null);

  /** Keeps as many inputs as the kind takes. */
  function fitInputs() {
    const k = calcKind(draft.kind);
    if (draft.inputs.length > k.max) draft.inputs.length = k.max;
    while (draft.inputs.length < k.min) draft.inputs.push('');
  }
  fitInputs();

  /** @param {Partial<typeof draft>} patch */
  const set = (patch) => {
    Object.assign(draft, patch);
    error = '';
    dlg.requestUpdate();
  };
  const canSave = () => !!draft.name.trim() && draft.inputs.every((s) => s.trim()) && (isNew || changed());

  /** The value now, from the values the editor loaded (loaded again while it is open). */
  function now() {
    const inputs = draft.inputs.map((s) => s.trim());
    const v = calcPreview({ ...draft, inputs }, valueOf);
    const gone = inputs.find((s) => s && valueOf(s) == null);
    if (typeof v === 'number') {
      return html`<cd-note heading=${tr('nowIs', { v: valueText(v, unitOf(inputs[0])) })}
        text=${draft.kind === 'moving_average' ? tr('averagedLater') : ''}></cd-note>`;
    }
    return html`<cd-note text=${gone ? tr('noValueFrom', { name: signalTitle(sigs.items, gone) }) : tr('chooseAll')}></cd-note>`;
  }

  function inputs() {
    const k = calcKind(draft.kind);
    const labels = draft.kind === 'difference' ? [tr('sensor'), tr('minus')] : null;
    const fields = draft.inputs.map((s, i) => {
      const name = s.trim();
      const value = valueText(valueOf(name), unitOf(name));
      const title = name ? signalTitle(sigs.items, name) : '';
      return html`<cd-toolbar>
        <cd-signal-field grow label=${labels ? labels[i] : tr('sensorN', { i: i + 1 })} ?hide-label=${!labels} .items=${items} .value=${s} ?disabled=${!here}
          status=${!value ? '' : title !== name ? tr('titleValue', { title, value }) : tr('valueNow', { value })}
          @input=${(/** @type {Event} */ e) => { draft.inputs[i] = /** @type {any} */ (e.currentTarget).value; set({}); }}></cd-signal-field>
        ${draft.inputs.length > k.min && here ? html`<cd-button icon-only small icon="x" label=${tr('removeSensor', { i: i + 1 })}
          @click=${() => { draft.inputs.splice(i, 1); set({}); }}></cd-button>` : nothing}
      </cd-toolbar>`;
    });
    const add = draft.inputs.length < k.max && k.max > 1 && here
      ? html`<cd-button small ghost icon="plus" label=${tr('addSensor')} @click=${() => { draft.inputs.push(''); set({}); }}></cd-button>`
      : nothing;
    return html`<cd-form-row group label=${k.max > 1 ? tr('sensors') : tr('sensor')} .content=${html`<cd-stack>${fields}${add}</cd-stack>`}></cd-form-row>`;
  }

  function extra() {
    const unit = unitOf(draft.inputs[0]?.trim() || '');
    if (draft.kind === 'offset') {
      return html`<cd-field layout="row" label=${tr('offset')} type="number" size="s" step="0.1" min=${-(limits.offset || 1000)} max=${limits.offset || 1000}
        unit=${unit} .value=${draft.offset} ?disabled=${!here} help=${tr('offsetHelp')}
        @change=${(/** @type {Event} */ e) => set({ offset: /** @type {any} */ (e.currentTarget).value })}></cd-field>`;
    }
    if (draft.kind === 'moving_average') {
      return html`<cd-field layout="row" label=${tr('over')} type="number" size="s" integer min=${limits.window_s?.[0] ?? 2} max=${limits.window_s?.[1] ?? 600}
        unit=${tr('seconds')} .value=${draft.window_s} ?disabled=${!here} help=${tr('overHelp')}
        @change=${(/** @type {Event} */ e) => set({ window_s: /** @type {any} */ (e.currentTarget).value })}></cd-field>`;
    }
    return nothing;
  }

  const [before, after = ''] = tr('itsSignal').split('{signal}');
  const body = () => html`<cd-stack gap="l">
    <cd-form>
      <cd-field layout="row" label=${tr('name')} placeholder=${tr('nameExample')} maxlength=${limits.name || 64} .value=${draft.name} ?disabled=${!here} ?autofocus=${here}
        @input=${(/** @type {Event} */ e) => set({ name: /** @type {any} */ (e.currentTarget).value })}></cd-field>
      <cd-select layout="row" label=${tr('kind')} settle="-1" .options=${CALC_KINDS.map((k) => ({ value: k.value, label: k.label }))} .value=${draft.kind}
        help=${calcKind(draft.kind).help} ?disabled=${!here}
        @change=${(/** @type {Event} */ e) => { draft.kind = /** @type {any} */ (e.currentTarget).value; fitInputs(); set({}); }}></cd-select>
      ${inputs()}
      ${extra()}
    </cd-form>
    ${now()}
    ${c ? html`<cd-prose><p>${before}<code>${c.signal}</code>${after}</p></cd-prose>` : nothing}
    ${error ? html`<cd-note tone="bad" live text=${error}></cd-note>` : nothing}
  </cd-stack>`;

  const footer = () => html`${!isNew && here ? html`<cd-button class="left" ghost icon="trash" label=${tr('delete')} @click=${() => remove()}></cd-button>` : nothing}
    <cd-button label=${here ? tr('cancel') : tr('close')} @click=${() => dlg.tryClose()}></cd-button>
    ${here ? html`<cd-button primary label=${isNew ? tr('create') : tr('save')} busy-label=${isNew ? tr('creating') : tr('saving')} ?disabled=${!canSave()}
      @click=${(/** @type {Event} */ e) => save(/** @type {any} */ (e.currentTarget))}></cd-button>` : nothing}`;

  const dlg = openDialog({
    heading: isNew ? tr('newCalc') : c.name,
    size: 'm',
    body,
    footer,
    unsaved: () => (here && changed() ? (isNew ? tr('theNew') : tr('theChanges', { name: c.name })) : null),
  });

  // The values move while the dialog is open.
  const life = new AbortController();
  dlg.addEventListener('close', () => life.abort());
  poll(async () => {
    try { sigs = await loadSignals(); } catch { return; }
    if (!life.signal.aborted) dlg.requestUpdate();
  }, 2000, life.signal);

  /** @param {import('../kit/button.js').CdButton} button */
  async function save(button) {
    const out = { name: draft.name.trim(), kind: draft.kind, inputs: draft.inputs.map((s) => s.trim()), offset: draft.offset, window_s: draft.window_s };
    await button.run(async () => {
      try {
        const res = isNew ? await api.post('/api/sensors/calculated', out) : await api.put(`/api/sensors/calculated/${enc(c.id)}`, out);
        const made = res?.sensor || out;
        toast(isNew ? tr('made', { name: made.name, id: made.id }) : tr('saved', { name: made.name }), { kind: 'ok', timeout: 4000 });
        dlg.close();
        onDone();
      } catch (e) {
        error = /** @type {any} */ (e)?.message || String(e);
        dlg.requestUpdate();
      }
    });
  }

  async function remove() {
    const ok = await confirmDialog({
      heading: tr('deleteAsk', { name: c.name }),
      message: tr('deleteText'),
    });
    if (!ok) return;
    try {
      await api.del(`/api/sensors/calculated/${enc(c.id)}`);
      toast(tr('deleted', { name: c.name }), { kind: 'ok', timeout: 2400 });
      dlg.close();
      onDone();
    } catch (e) { reportError(e, tr('deleteFailed', { name: c.name })); }
  }
}
