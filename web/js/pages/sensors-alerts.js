// @ts-check
// Monitor › Alerts (`#/monitor/alerts`): rules that watch a sensor (above or below
// a limit for some seconds, or without a value), the fans and pumps (one stops, or
// Candela can't control it), or a part critically hot (the levels of Cooling ›
// Safety; never a shutdown for the processor alone), and act: a
// notice on every page and in Windows, with a sound, another profile while the alert
// lasts, or a shutdown or sleep after a countdown that can be cancelled. Below the
// rules: what happened lately.

import { api, reportError, store, toast } from '../core.js';
import { CdElement } from '../base/element.js';
import { html, live, nothing, repeat } from '../base/lit.js';
import { confirmDialog, openDialog } from '../kit/dialog.js';
import { actions } from '../kit/menu.js';
import '../kit/button.js';
import '../kit/card.js';
import '../kit/checkbox.js';
import '../kit/display.js';
import '../kit/events.js';
import '../kit/field.js';
import '../kit/form-row.js';
import '../kit/layout.js';
import '../kit/list.js';
import '../kit/segmented.js';
import '../kit/select.js';
import '../kit/signal-field.js';
import '../kit/switch.js';
import { enc, isObj, num } from '../lib/util.js';
import { fmtValue, listText } from '../lib/format.js';
import { actionsText, conditionText, CONDITIONS, logWhat, nameToSave, secondsText, titleOf, watchesChannels, watchesSignal } from '../lib/alerts.js';
import { signalTitle } from '../lib/signals.js';
import { channelName as fanName, valueName } from '../lib/reading-names.js';
import { VOLUME, WINDOWS } from '../lib/sounds.js';
import { findDevice, loadFans } from '../data.js';
import { poll } from '../ui.js';
import { onThisPc } from '../shell.js';
import { loadSounds } from '../editors/sound-field.js';
import { loadSignals } from './sensors-calculated.js';
import { messages } from '../lib/i18n.js';
import { getHistory } from '../lib/history.js';

const tr = messages('monitor.alerts', {
  critical: 'On when the CPU, the graphics card or the coolant reaches its critical temperature, whether Candela runs a fan or not. {link} sets the temperatures.',
  powerCritical: 'Not for the processor: it protects itself. The graphics card or the coolant starts the countdown.',
  watches: 'Watches {parts}',
  'part.gpu': 'the graphics card',
  'part.coolant': 'the coolant',
  coolingSafety: 'Cooling › Safety',
  seconds: 'seconds',
  about: 'Rules that act when something goes wrong.',
  aboutMore: 'They watch your sensors, fans and pumps, and act: a notice on every page, another profile while it lasts, or shutting the PC down after a countdown you can cancel.',
  soundHelp: 'Windows default is silent in full-screen games and with Do Not Disturb on. Candela’s sounds and your own are heard then too.',
  powerNone: 'Nothing',
  powerShutdown: 'Shut down',
  powerSuspend: 'Sleep',
  shutdownForces: 'Open programs close without saving.',
  'state.on': 'On',
  'state.waiting': 'Pending',
  'state.ok': 'OK',
  'state.off': 'Off',
  'state.invalid': 'Needs a fix',
  'state.unwatched': 'Not watched',
  isOn: '“{name}” is on',
  isOff: '“{name}” is off',
  changeFailed: 'Couldn’t change “{name}”',
  onForText: 'On for {since}: {text}',
  onFor: 'On for {since}',
  holdsFor: 'Holds for {since} of {time}',
  edit: 'Edit…',
  turnOff: 'Turn off',
  turnOn: 'Turn on',
  noValue: 'no value',
  alertName: 'Alert “{name}”',
  nothingYet: 'Nothing yet.',
  happened: 'What happened',
  newAlert: 'New alert',
  needsNewer: 'Alerts need a newer version of the Candela service.',
  loadFailed: 'Couldn’t load the alerts.',
  loading: 'Loading…',
  none: 'No alerts',
  noneText: 'An alert can tell you when a fan or pump stops or a sensor passes a limit, switch the profile while it lasts, or shut the PC down.',
  alerts: 'Alerts',
  aboutAlerts: 'About alerts',
  onThePc: 'Alerts can be made and changed on the PC Candela runs on. A countdown to a shutdown can be cancelled from here too.',
  demo: 'Demo mode: a shutdown or sleep is only written to the log; the PC stays on.',
  happenedHelp: 'Newest first; also in the service’s log.',
  titleNoValue: '{title}: no value now',
  noValueNow: 'no value now',
  titleValue: '{title}: {value} now',
  valueNow: '{value} now',
  forLost: 'How long it has no value before the alert starts. Sensors that are slow to appear after a start get {time} first.',
  forPower: 'How long it must hold before the alert starts. At least {time} when it shuts down or sleeps, so one bad reading can’t do it.',
  forPlain: 'How long it must hold before the alert starts; 0 starts it at once.',
  fans: 'Fans and pumps',
  tickStalled: 'Tick the ones to watch; none ticked watches every fan and pump that reports its speed.',
  tickSlower: 'Tick the ones to watch; none ticked watches every fan and pump measured with Cooling’s “Test fans…”.',
  tickControl: 'Tick the ones to watch; none ticked watches every fan and pump Candela sets the speed of.',
  away: '{name}, not connected now',
  noFans: 'No fan or pump channels found.',
  sensor: 'Sensor',
  above: 'Above',
  below: 'Below',
  endsBy: 'Ends when back by',
  endsAbove: 'It ends once the value is this far back under the limit, so a value near the limit doesn’t switch it on and off.',
  endsBelow: 'It ends once the value is this far back over the limit, so a value near the limit doesn’t switch it on and off.',
  forAtLeast: 'For at least',
  name: 'Name',
  nameExample: 'Coolant too warm',
  when: 'When',
  whatItDoes: 'What it does',
  notice: 'Notice',
  noticeWindows: 'On every page, and as a Windows notification',
  noticeDesktop: 'On every page, and as a desktop notification',
  shutdownAsks: 'This PC asks for a password to shut down, so the alert would leave it on. A polkit rule allows it: see Alerts in the guide.',
  suspendAsks: 'This PC asks for a password to go to sleep, so the alert would leave it on. A polkit rule allows it: see Alerts in the guide.',
  shutdownNo: 'This PC doesn’t let Candela shut it down.',
  suspendNo: 'This PC can’t go to sleep.',
  suspendHibernates: 'This PC can’t go to sleep, so the alert hibernates it.',
  suspendShutsDown: 'This PC can neither sleep nor hibernate, so the alert shuts it down.',
  noticePages: 'On every page of this website',
  profile: 'Profile',
  dontSwitch: 'Don’t switch',
  profileHelp: 'Runs while the alert lasts, then the profile before it comes back. Your own choice of a profile still wins.',
  power: 'Power',
  countdown: 'Countdown',
  countdownHelp: 'First a countdown shows on every page, with a button that cancels it; the tray app opens Candela’s window for it, and its menu can cancel it too. Never in Candela’s first {time} after it starts, so a PC that starts hot can’t turn itself off again and again.',
  delete: 'Delete',
  cancel: 'Cancel',
  close: 'Close',
  create: 'Create',
  save: 'Save',
  creating: 'Creating…',
  saving: 'Saving…',
  theNew: 'the new alert',
  theChanges: 'the changes to “{name}”',
  made: '“{name}” made',
  saved: '“{name}” saved',
  deleteAsk: 'Delete “{name}”?',
  deleteText: 'It stops watching at once; if it is on now, it ends.',
  deleted: '“{name}” deleted',
  deleteFailed: 'Couldn’t delete “{name}”',
});

/** @typedef {import('./sensors-calculated.js').Signals} Signals */
/** @typedef {import('../kit/display.js').Tone} Tone */

const TEXT = tr('about');
const HELP = tr('aboutMore');
const SOUND_HELP = tr('soundHelp');
/**
 * Where an alert's notice shows: also as Windows' notification, or as the desktop's
 * on Linux where a desktop shows them. @param {any} status
 */
const noticeText = (status) => status?.platform === 'windows' ? tr('noticeWindows')
  : status?.platform === 'linux' && status?.desktop_notifications === true ? tr('noticeDesktop') : tr('noticePages');
const POWER = [{ value: 'none', label: tr('powerNone') }, { value: 'shutdown', label: tr('powerShutdown') }, { value: 'suspend', label: tr('powerSuspend') }];
/**
 * How long a new alert waits, for conditions with a time of their own: a controller
 * may take half a minute to be back; a fan counts as slower once it was for a minute.
 * @type {Record<string, number>}
 */
const WAITS = { critical: 0, no_control: 45, slower: 0, danger: 0 };

/** @type {Record<string, [string, Tone]>} */
const STATE = {
  on: [tr('state.on'), 'bad'], waiting: [tr('state.waiting'), 'warn'], ok: [tr('state.ok'), ''], off: [tr('state.off'), ''], invalid: [tr('state.invalid'), 'warn'],
  unwatched: [tr('state.unwatched'), ''],
};

/**
 * A critical temperature's rule without the processor's temperature: the parts it
 * watches (`watched` of `GET /api/alerts`), else nothing.
 * @param {any} x
 */
function watchedText(x) {
  const parts = Array.isArray(x.watched) ? x.watched : [];
  if (x.when !== 'critical' || x.state !== 'ok' || !parts.length || parts.includes('cpu')) return '';
  const names = parts.map((/** @type {string} */ p) => (p === 'gpu' ? tr('part.gpu') : tr('part.coolant')));
  return tr('watches', { parts: listText(names) });
}

/** A message with {link} in it, as its text before the link, the link and the text after. @param {string} text @param {unknown} link */
function linked(text, link) {
  const [before, after = ''] = text.split('{link}');
  return html`${before}${link}${after}`;
}

/** A log entry's badge colour. @param {string} w @returns {Tone} */
const logTone = (w) => (w === 'started' || w === 'failed' || w === 'still_on' ? 'bad'
  : w === 'countdown' || w === 'shutdown' || w === 'suspend' || w === 'waiting' ? 'warn'
    : w === 'ended' || w === 'cancelled' || w === 'stopped' ? 'ok' : '');

/** A channel of a rule for people: "Pump (Galahad II LCD)". @param {{ device: string, channel: string }} ref */
function channelName(ref) {
  const c = (store.fans?.channels || []).find((/** @type {any} */ x) => x.device === ref.device && x.channel === ref.channel);
  const name = c ? fanName(c) : ref.channel;
  const dev = c?.device_name || findDevice(ref.device)?.name || ref.device;
  return `${name} (${dev})`;
}

/** A rule as the service takes it: without the state the list adds. @param {any} r */
function ruleBody(r) {
  const { id, name, enabled, when, signal, limit, for_s, hysteresis, channels, notify, sound, sound_volume, profile, power, countdown_s } = r;
  return { id, name, enabled, when, signal, limit, for_s, hysteresis, channels, notify, sound, sound_volume, profile: profile || null, power, countdown_s };
}

/** The tab: the rules with their state now, and the log. */
class SensorAlerts extends CdElement {
  static boxless = true;
  static properties = {
    data: { state: true },
    error: { state: true },
    signals: { state: true },
  };

  constructor() {
    super();
    /** @type {any} */
    this.data = null;
    /** @type {any} */
    this.error = null;
    /** @type {Signals} */
    this.signals = { values: {}, items: [] };
    /** Rules whose switch waits for the service. @type {Set<string>} */
    this.saving = new Set();
    /** @type {{ now(): void }} */
    this.poller = { now() {} };
  }

  connectedCallback() {
    super.connectedCallback();
    const life = this.life;
    this.poller = poll(() => this.#refresh(life), 1000, life);
    loadSignals().then((s) => { if (!life.aborted) this.signals = s; }).catch(() => {});
    loadFans().catch(() => {});
  }

  /** @param {AbortSignal} life */
  async #refresh(life) {
    let d;
    try { d = await api.get('/api/alerts'); } catch (e) {
      if (!life.aborted && !this.data) this.error = e;
      return;
    }
    if (life.aborted || !isObj(d)) return;
    this.error = null;
    this.data = d;
  }

  /** @param {any} r */
  async #edit(r) {
    const life = this.life;
    await Promise.all([
      loadSignals().then((s) => { this.signals = s; }).catch(() => { /* names stay as they are */ }),
      loadFans().catch(() => {}),
      loadSounds(),
    ]);
    if (life.aborted) return;
    alertEditor(r, { signals: this.signals, data: this.data, onDone: () => this.poller.now() });
  }

  /** @param {any} r @param {import('../kit/switch.js').CdSwitch} sw */
  async #enable(r, sw) {
    const on = sw.checked;
    this.saving.add(r.id);
    this.requestUpdate();
    try {
      await api.put(`/api/alerts/${enc(r.id)}`, { ...ruleBody(r), enabled: on });
      toast(on ? tr('isOn', { name: titleOf(r) }) : tr('isOff', { name: titleOf(r) }), { kind: 'ok', timeout: 1800 });
    } catch (e) {
      sw.checked = !on;
      reportError(e, tr('changeFailed', { name: titleOf(r) }));
    }
    this.saving.delete(r.id);
    this.requestUpdate();
    this.poller.now();
  }

  /** @param {any} x @param {boolean} here */
  #row(x, here) {
    const [state, tone] = STATE[x.state] || STATE.ok;
    const since = typeof x.since_s === 'number' ? secondsText(x.since_s) : '';
    const now = x.state === 'on' ? (x.text ? tr('onForText', { since, text: x.text }) : tr('onFor', { since }))
      : x.state === 'waiting' ? tr('holdsFor', { since, time: secondsText(x.for_s) })
        : x.state === 'invalid' ? String(x.error || '') : watchedText(x);
    const nameOf = (/** @type {string} */ s) => {
      const known = signalTitle(this.signals.items, s);
      return known === s ? valueName(x.signal_name || s) : known;
    };
    const has = typeof x.value === 'number';
    // Its context menu: edit it, or turn it on or off as its switch does.
    const menu = { name: titleOf(x), items: (/** @type {Element | undefined} */ target) => {
      const sw = /** @type {any} */ (target?.closest('cd-item')?.querySelector('cd-switch'));
      return [
        { label: tr('edit'), icon: 'edit', run: () => this.#edit(x) },
        { label: x.enabled ? tr('turnOff') : tr('turnOn'), icon: 'power', disabled: !here || this.saving.has(x.id) || !sw,
          run: () => { sw.checked = !x.enabled; this.#enable(x, sw); } },
      ];
    } };
    return html`<cd-item ${actions(menu)} heading=${titleOf(x)} description=${[conditionText(x, { name: nameOf, unit: x.unit || '', channel: channelName }), ...actionsText(x)].join(' · ')}
      status=${now} tone=${x.state === 'on' ? 'bad' : x.state === 'invalid' ? 'warn' : ''} ?dim=${x.state === 'off'}
      value=${watchesSignal(x.when) ? (has ? (typeof x.value_text === 'string' && x.value_text ? x.value_text : `${fmtValue(x.value, x.unit)}${x.unit ? ` ${x.unit}` : ''}`) : tr('noValue')) : ''} value-tone=${has ? '' : 'faint'}
      .start=${html`<cd-switch hide-label label=${tr('alertName', { name: titleOf(x) })} .checked=${live(!!x.enabled)} ?disabled=${!here || this.saving.has(x.id)}
        @change=${(/** @type {Event} */ e) => this.#enable(x, /** @type {any} */ (e.currentTarget))}></cd-switch>`}
      .end=${html`<cd-badge tone=${tone}>${state}</cd-badge>`}
      open @open=${() => this.#edit(x)}></cd-item>`;
  }

  /** @param {any[]} log */
  #log(log) {
    if (!log.length) return html`<cd-prose><p>${tr('nothingYet')}</p></cd-prose>`;
    /** @type {Map<string, number>} */
    const seen = new Map();
    const events = log.filter(isObj).map((e) => {
      const base = `${e.at_ms}\u0000${e.name}\u0000${e.what}`;
      const n = (seen.get(base) || 0) + 1;
      seen.set(base, n);
      return { key: `${base}\u0000${n}`, at: num(e.at_ms), what: logWhat(e.what), tone: logTone(e.what), heading: String(e.name ?? ''), text: String(e.text ?? '') };
    });
    return html`<cd-event-list label=${tr('happened')} .events=${events}></cd-event-list>`;
  }

  render() {
    const here = onThisPc();
    const d = this.data;
    const rules = Array.isArray(d?.alerts) ? d.alerts.filter(isObj) : [];
    const full = rules.length >= num(d?.limits?.alerts, 32);
    const add = () => html`<cd-button icon="plus" label=${tr('newAlert')} ?disabled=${!here || full} @click=${() => this.#edit(null)}></cd-button>`;
    let list;
    if (!d) {
      list = this.error
        ? (this.error.missing ? html`<cd-note text=${tr('needsNewer')}></cd-note>`
          : html`<cd-note tone="bad" heading=${tr('loadFailed')} text=${this.error.message || String(this.error)}></cd-note>`)
        : html`<cd-toolbar text=${tr('loading')}></cd-toolbar>`;
    } else if (!rules.length) {
      list = html`<cd-empty heading=${tr('none')}
        text=${tr('noneText')}
        .actions=${here ? add() : nothing}></cd-empty>`;
    } else {
      list = html`<cd-list label=${tr('alerts')}>${repeat(rules, (r) => r.id, (r) => this.#row(r, here))}</cd-list>`;
    }
    return html`<cd-section .actions=${html`<cd-help label=${tr('aboutAlerts')} .text=${[TEXT, HELP]}></cd-help>${add()}`}>
        ${here ? nothing : html`<cd-note text=${tr('onThePc')}></cd-note>`}
        ${d?.demo ? html`<cd-note text=${tr('demo')}></cd-note>` : nothing}
        ${list}
      </cd-section>
      ${d ? html`<cd-card heading=${tr('happened')} help=${tr('happenedHelp')}>
        ${this.#log(Array.isArray(d.log) ? d.log : [])}</cd-card>` : nothing}`;
  }
}
customElements.define('cd-sensor-alerts', SensorAlerts);

/**
 * The dialog that makes or changes an alert (`r` null: a new one).
 * @param {any} r
 * @param {{ signals: Signals, data: any, onDone: () => void }} opts
 */
/** A limit a person would type: rounded to a step that suits its size. @param {number} v @param {boolean} up */
function roundLimit(v, up) {
  const size = Math.abs(v);
  const step = size < 20 ? 1 : size < 200 ? 5 : size < 2000 ? 50 : 500;
  return (up ? Math.ceil(v / step) : Math.floor(v / step)) * step;
}

/**
 * A first limit for an alert on `signal`: the reading's own limit where it has one
 * (a drive's), else its highest of the last day with some room (its lowest for
 * `below`), else its value now; null without any. The hysteresis about 3 % of it.
 * @param {Signals} sigs @param {string} signal @param {boolean} above
 * @returns {Promise<{ limit: number, hysteresis: number } | null>}
 */
async function limitFor(sigs, signal, above) {
  const own = sigs.values[`${signal}_limit`];
  let limit = typeof own === 'number' && above ? own : null;
  if (limit === null) {
    let seen = /** @type {number[]} */ ([]);
    try {
      const a = await getHistory({ readings: [signal], from: '-1d', step: 600 });
      const r = (a?.readings || []).find((/** @type {any} */ x) => x.name === signal);
      seen = (above ? r?.max : r?.min) ?? r?.v ?? [];
    } catch { /* no history: the value now */ }
    const vals = [...seen, sigs.values[signal]].filter((v) => typeof v === 'number' && Number.isFinite(v));
    if (!vals.length) return null;
    const far = above ? Math.max(...vals) : Math.min(...vals);
    const room = Math.max(Math.abs(far) * 0.1, 1);
    limit = roundLimit(above ? far + room : Math.max(0, far - room), above);
  }
  return { limit, hysteresis: Math.max(0.1, Math.round(Math.abs(limit) * 0.03 * 10) / 10) };
}

function alertEditor(r, { signals, data, onDone }) {
  const isNew = !r;
  const here = onThisPc();
  const limits = isObj(data?.limits) ? data.limits : {};
  const powerFor = num(limits.power_for_s, 5);
  const draft = {
    name: titleOf(r),
    when: r?.when || 'above',
    signal: r?.signal || '',
    limit: typeof r?.limit === 'number' ? r.limit : 60,
    for_s: typeof r?.for_s === 'number' ? r.for_s : 10,
    hysteresis: typeof r?.hysteresis === 'number' ? r.hysteresis : 2,
    channels: /** @type {{ device: string, channel: string }[]} */ (Array.isArray(r?.channels) ? r.channels.map((/** @type {any} */ c) => ({ device: c.device, channel: c.channel })) : []),
    notify: r ? r.notify !== false : true,
    sound: r?.sound || WINDOWS,
    sound_volume: num(r?.sound_volume, VOLUME),
    profile: /** @type {string | null} */ (r?.profile || null),
    power: r?.power || 'none',
    countdown_s: typeof r?.countdown_s === 'number' ? r.countdown_s : 60,
  };
  const saved = JSON.stringify(draft);
  const changed = () => JSON.stringify(draft) !== saved;
  let sigs = signals;
  let error = '';
  const unitOf = (/** @type {string} */ s) => sigs.items.find((it) => it.value === s)?.unit || (s === r?.signal ? r?.unit || '' : '');

  /** A new alert's limit follows the sensor chosen until one is typed. */
  let limitTyped = !isNew;
  /** @param {Partial<typeof draft>} patch */
  const set = (patch) => {
    Object.assign(draft, patch);
    error = '';
    if ('limit' in patch || 'hysteresis' in patch) limitTyped = true;
    else if (!limitTyped && draft.signal && (draft.when === 'above' || draft.when === 'below') && ('signal' in patch || 'when' in patch)) {
      const [signal, above] = [draft.signal, draft.when === 'above'];
      limitFor(sigs, signal, above).then((g) => {
        if (!g || limitTyped || draft.signal !== signal || (draft.when === 'above') !== above) return;
        Object.assign(draft, g);
        dlg.requestUpdate();
      });
    }
    dlg.requestUpdate();
  };
  const canSave = () => !!draft.name.trim() && !(watchesSignal(draft.when) && !draft.signal.trim()) && (isNew || changed());
  /** @param {Event} e */
  const valueOf = (e) => /** @type {any} */ (e.currentTarget).value;

  /** The chosen sensor's value now. */
  function signalNow() {
    if (!draft.signal) return '';
    const u = unitOf(draft.signal);
    const v = sigs.values[draft.signal];
    const title = signalTitle(sigs.items, draft.signal);
    const named = title !== draft.signal;
    if (typeof v !== 'number') return named ? tr('titleNoValue', { title }) : tr('noValueNow');
    const value = `${fmtValue(v, u)}${u ? ` ${u}` : ''}`;
    return named ? tr('titleValue', { title, value }) : tr('valueNow', { value });
  }

  function forHelp() {
    if (draft.when === 'lost') return tr('forLost', { time: secondsText(num(data?.lost_grace_s, 60)) });
    if (draft.power !== 'none') return tr('forPower', { time: secondsText(powerFor) });
    return tr('forPlain');
  }

  /** Fans and pumps to watch: none ticked is any of them. */
  function channels() {
    const list = store.fans?.channels || [];
    const key = (/** @type {{ device: string, channel: string }} */ c) => `${c.device}\u0000${c.channel}`;
    const picked = new Set(draft.channels.map(key));
    const away = draft.channels.filter((c) => !list.some((/** @type {any} */ x) => key(x) === key(c)));
    const box = (/** @type {any} */ c, /** @type {string} */ text) => html`<cd-checkbox label=${text} icon=${c.kind === 'pump' ? 'pump' : 'fan'}
      .checked=${picked.has(key(c))} ?disabled=${!here}
      @change=${(/** @type {Event} */ e) => set({
        channels: /** @type {any} */ (e.currentTarget).checked ? [...draft.channels, { device: c.device, channel: c.channel }] : draft.channels.filter((x) => key(x) !== key(c)),
      })}></cd-checkbox>`;
    return html`<cd-form-row group label=${tr('fans')} help=${draft.when === 'stalled' ? tr('tickStalled')
      : draft.when === 'slower' ? tr('tickSlower')
        : tr('tickControl')}
      .content=${list.length || away.length
        ? html`<cd-stack gap="s">${list.map((/** @type {any} */ c) => box(c, channelName(c)))}${away.map((c) => box(c, tr('away', { name: channelName(c) })))}</cd-stack>`
        : html`<cd-prose><p>${tr('noFans')}</p></cd-prose>`}></cd-form-row>`;
  }

  function when() {
    const w = draft.when;
    const unit = unitOf(draft.signal);
    return html`
      ${watchesSignal(w) ? html`<cd-signal-field layout="row" label=${tr('sensor')} .items=${() => sigs.items} .value=${draft.signal} status=${signalNow()} ?disabled=${!here}
        @input=${(/** @type {Event} */ e) => set({ signal: String(valueOf(e)).trim() })}></cd-signal-field>` : nothing}
      ${w === 'above' || w === 'below' ? html`
        <cd-field layout="row" label=${w === 'above' ? tr('above') : tr('below')} type="number" size="s" unit=${unit} .value=${draft.limit} ?disabled=${!here}
          max=${unit === '°C' ? 150 : nothing}
          @change=${(/** @type {Event} */ e) => set({ limit: valueOf(e) })}></cd-field>
        <cd-field layout="row" label=${tr('endsBy')} type="number" size="s" min="0" max="1000" unit=${unit} .value=${draft.hysteresis} ?disabled=${!here}
          help=${w === 'above' ? tr('endsAbove')
            : tr('endsBelow')}
          @change=${(/** @type {Event} */ e) => set({ hysteresis: valueOf(e) })}></cd-field>` : nothing}
      ${watchesChannels(w) ? channels() : nothing}
      ${w === 'critical' ? html`<cd-note><p>${linked(tr('critical'), html`<a href="#/cooling/safety">${tr('coolingSafety')}</a>`)}</p></cd-note>` : nothing}
      <cd-field layout="row" label=${tr('forAtLeast')} type="number" size="s" integer unit=${tr('seconds')} min=${draft.power !== 'none' ? powerFor : 0}
        max=${limits.for_s?.[1] ?? 3600} .value=${draft.for_s} help=${forHelp()} ?disabled=${!here}
        @change=${(/** @type {Event} */ e) => set({ for_s: valueOf(e) })}></cd-field>`;
  }

  /** @param {string} power */
  function setPower(power) {
    set({ power, ...(power !== 'none' && draft.for_s < powerFor ? { for_s: powerFor } : {}) });
  }

  /** logind's answer (`power_allowed`) when it isn't yes, or what Windows does instead of sleeping, said before it matters. */
  const powerRefused = () => {
    const said = draft.power === 'none' ? null : data?.power_allowed?.[draft.power];
    if (typeof said !== 'string' || said === 'yes') return nothing;
    const key = draft.power === 'suspend'
      ? ({ challenge: 'suspendAsks', hibernate: 'suspendHibernates', shutdown: 'suspendShutsDown' }[said] ?? 'suspendNo')
      : (said === 'challenge' ? 'shutdownAsks' : 'shutdownNo');
    return html`<cd-note tone="warn" text=${tr(key)}></cd-note>`;
  };
  const powerHelp = () => [draft.when === 'critical' && tr('powerCritical'), draft.power === 'shutdown' && tr('shutdownForces')].filter(Boolean).join(' ');

  const body = () => html`<cd-stack gap="l">
    <cd-form>
      <cd-field layout="row" label=${tr('name')} placeholder=${tr('nameExample')} maxlength="64" .value=${draft.name} ?disabled=${!here} ?autofocus=${here}
        @input=${(/** @type {Event} */ e) => set({ name: valueOf(e) })}></cd-field>
      <cd-select layout="row" label=${tr('when')} settle="-1" .options=${CONDITIONS.map((c) => ({ value: c.value, label: c.label }))} .value=${draft.when} ?disabled=${!here}
        @change=${(/** @type {Event} */ e) => set({ when: valueOf(e), ...(!r && valueOf(e) in WAITS ? { for_s: WAITS[valueOf(e)] } : {}) })}></cd-select>
      ${when()}
    </cd-form>
    <cd-section heading=${tr('whatItDoes')} level="3">
      <cd-form>
        <cd-switch layout="row" label=${tr('notice')} text=${noticeText(store.status)} .checked=${draft.notify} ?disabled=${!here}
          @change=${(/** @type {Event} */ e) => set({ notify: /** @type {any} */ (e.currentTarget).checked })}></cd-switch>
        ${draft.notify ? html`<cd-sound-field by-windows .value=${draft.sound} .volume=${draft.sound_volume} help=${SOUND_HELP} ?disabled=${!here}
          @change=${(/** @type {Event} */ e) => { const { value, volume } = /** @type {any} */ (e.currentTarget); set({ sound: value, sound_volume: volume }); }}></cd-sound-field>` : nothing}
        <cd-select layout="row" label=${tr('profile')} settle="-1" .value=${draft.profile || ''} ?disabled=${!here}
          .options=${[{ value: '', label: tr('dontSwitch') }, ...(store.profileNames || []).map((/** @type {string} */ p) => ({ value: p, label: p }))]}
          help=${tr('profileHelp')}
          @change=${(/** @type {Event} */ e) => set({ profile: valueOf(e) || null })}></cd-select>
        <cd-segmented layout="row" label=${tr('power')} small .options=${POWER} .value=${draft.power} ?disabled=${!here} help=${powerHelp()}
          @change=${(/** @type {Event} */ e) => setPower(valueOf(e))}></cd-segmented>
        ${powerRefused()}
        ${draft.power !== 'none' ? html`<cd-field layout="row" label=${tr('countdown')} type="number" size="s" integer unit=${tr('seconds')}
          min=${limits.countdown_s?.[0] ?? 10} max=${limits.countdown_s?.[1] ?? 600} .value=${draft.countdown_s} ?disabled=${!here}
          help=${tr('countdownHelp', { time: secondsText(num(data?.power_grace_s, 120)) })}
          @change=${(/** @type {Event} */ e) => set({ countdown_s: valueOf(e) })}></cd-field>` : nothing}
      </cd-form>
    </cd-section>
    ${error ? html`<cd-note tone="bad" live text=${error}></cd-note>` : nothing}
  </cd-stack>`;

  const footer = () => html`${!isNew && here ? html`<cd-button class="left" ghost icon="trash" label=${tr('delete')} @click=${() => remove()}></cd-button>` : nothing}
    <cd-button label=${here ? tr('cancel') : tr('close')} @click=${() => dlg.tryClose()}></cd-button>
    ${here ? html`<cd-button primary label=${isNew ? tr('create') : tr('save')} busy-label=${isNew ? tr('creating') : tr('saving')} ?disabled=${!canSave()}
      @click=${(/** @type {Event} */ e) => save(/** @type {any} */ (e.currentTarget))}></cd-button>` : nothing}`;

  const dlg = openDialog({
    heading: isNew ? tr('newAlert') : titleOf(r),
    size: 'm',
    body,
    footer,
    unsaved: () => (here && changed() ? (isNew ? tr('theNew') : tr('theChanges', { name: titleOf(r) })) : null),
  });

  // The sensor's value moves while the dialog is open.
  const life = new AbortController();
  dlg.addEventListener('close', () => life.abort());
  poll(async () => {
    try { sigs = await loadSignals(); } catch { return; }
    if (!life.signal.aborted) dlg.requestUpdate();
  }, 2000, life.signal);

  /** @param {import('../kit/button.js').CdButton} button */
  async function save(button) {
    const out = { ...draft, name: nameToSave(r, draft.name), signal: watchesSignal(draft.when) ? draft.signal.trim() : '', enabled: r ? r.enabled !== false : true };
    if (!watchesChannels(draft.when)) out.channels = [];
    await button.run(async () => {
      try {
        if (isNew) await api.post('/api/alerts', out);
        else await api.put(`/api/alerts/${enc(r.id)}`, out);
        toast(isNew ? tr('made', { name: draft.name.trim() }) : tr('saved', { name: draft.name.trim() }), { kind: 'ok', timeout: 2400 });
        dlg.close();
        onDone();
      } catch (e) {
        error = /** @type {any} */ (e)?.message || String(e);
        dlg.requestUpdate();
      }
    });
  }

  async function remove() {
    const ok = await confirmDialog({ heading: tr('deleteAsk', { name: titleOf(r) }), message: tr('deleteText') });
    if (!ok) return;
    try {
      await api.del(`/api/alerts/${enc(r.id)}`);
      toast(tr('deleted', { name: titleOf(r) }), { kind: 'ok', timeout: 2400 });
      dlg.close();
      onDone();
    } catch (e) { reportError(e, tr('deleteFailed', { name: titleOf(r) })); }
  }
}
