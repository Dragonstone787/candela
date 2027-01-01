// @ts-check
// The demo's alerts (docs/develop/api/alerts.md): rules on a signal watch the moving values; the
// others (a fan that stopped, a lost controller) have nothing here to go off by. A countdown to a
// shutdown runs and can be cancelled; its end is only written down.

import { fmtNum } from '../js/lib/format.js';
import { clamp, clone, num } from '../js/lib/util.js';
import { words } from './words.js';

/** @typedef {import('./service.js').DemoService} DemoService */
/**
 * What a rule is doing: `holds` and `on` since when, `off` when its countdown runs out, `before` the profile it took the place of.
 * @typedef {{ holds: number | null, on: number | null, off: number | null, text: string | null, before: string | null, edits: number }} Doing
 */
/** @returns {Doing} */
const quiet = (edits = 0) => ({ holds: null, on: null, off: null, text: null, before: null, edits });

const FIELDS = {
  name: '', enabled: true, when: 'above', signal: '', limit: 0, for_s: 5, hysteresis: 2, channels: [], notify: true, sound: 'windows', sound_volume: 80, profile: null, power: 'none', countdown_s: 60,
};

/** Every signal's value; those that never move here are the recorded ones. @param {DemoService} s @returns {Record<string, number>} */
const valuesNow = (s) => ({ ...Object.fromEntries(s.recorded['/api/alerts'].is.alerts.filter((/** @type {any} */ r) => typeof r.value === 'number').map((/** @type {any} */ r) => [r.signal, r.value])), ...s.readings.signals(s.now()) });

/** Looks at every rule. @param {DemoService} s */
export function watch(s) {
  const t = s.now(), v = valuesNow(s);
  for (const r of s.state.alerts) {
    const d = s.alerted.get(r.id) ?? quiet(), value = v[r.signal], up = r.when === 'above';
    s.alerted.set(r.id, d);
    if (!r.enabled || (r.when !== 'above' && r.when !== 'below') || value === undefined) { s.alerted.set(r.id, quiet(d.edits)); continue; }
    if (d.on !== null) {
      if (up ? value <= r.limit - r.hysteresis : value >= r.limit + r.hysteresis) end(s, r, d);
      else if (d.off !== null && d.off <= t) { note(s, r, r.power, 'Demo: the PC stays on'); d.off = null; }
      continue;
    }
    d.holds = (up ? value > r.limit : value < r.limit) ? d.holds ?? t : null;
    if (d.holds === null || t - d.holds < r.for_s) continue;
    const sig = s.catalog.find((x) => x.name === r.signal), unit = sig?.unit ? ` ${sig.unit}` : '';
    Object.assign(d, { on: t, text: `${sig?.description ?? r.signal} at ${Number(value.toFixed(1))}${unit}, ${r.when} ${r.limit}${unit}${r.for_s ? ` for ${r.for_s} s` : ''}` });
    note(s, r, 'started', d.text ?? '');
    if (r.profile && s.state.profiles[r.profile]) { d.before = s.state.selected; s.quickAction({ action: 'profile', name: r.profile }); }
    if (r.power !== 'none') { d.off = t + r.countdown_s; note(s, r, 'countdown', d.text ?? ''); }
  }
}

/** The alert is over, and with it what it did. @param {DemoService} s @param {any} r @param {Doing} d */
function end(s, r, d) {
  if (d.off !== null) note(s, r, 'stopped', '');
  note(s, r, 'ended', '');
  if (d.before !== null && s.state.selected === r.profile) s.quickAction({ action: 'profile', name: d.before });
  s.alerted.set(r.id, quiet(d.edits));
}

/** `POST /api/alerts/cancel`: the countdown that runs. @param {DemoService} s */
export function cancel(s) {
  const r = s.state.alerts.find((/** @type {any} */ x) => s.alerted.get(x.id)?.off != null), d = r && s.alerted.get(r.id);
  if (d) { d.off = null; note(s, r, 'cancelled', ''); }
  return { ok: true, cancelled: !!d, live: live(s) };
}

/** @param {DemoService} s @param {any} r @param {string} what @param {string} text */
const note = (s, r, what, text) => { s.alertLog = [{ at_ms: Math.round(s.now() * 1000), alert: r.id, name: r.name, what, text }, ...s.alertLog].slice(0, 100); };

/** The alerts on now, for every page. @param {DemoService} s */
export function live(s) {
  const t = s.now(), last = s.state.alerts.find((/** @type {any} */ r) => s.alerted.get(r.id)?.off != null), until = last && s.alerted.get(last.id)?.off;
  return {
    countdown: last ? { id: last.id, name: last.name, action: last.power, left_s: Math.max(0, Math.round((until - t) * 10) / 10), total_s: last.countdown_s } : null, ended: [], language: 'en',
    active: s.state.alerts.flatMap((/** @type {any} */ r) => { const d = s.alerted.get(r.id); return d && d.on !== null ? [{ id: r.id, edits: d.edits, name: r.name, when: r.when, text: d.text, since_s: Math.round(t - d.on), notify: r.notify, sound: r.sound, profile: r.profile, power: r.power }] : []; }),
  };
}

/** `GET /api/alerts`. @param {DemoService} s @param {any} recorded */
export function alerts(s, recorded) {
  watch(s);
  const t = s.now(), v = valuesNow(s);
  return { ...recorded, live: live(s), log: s.alertLog, alerts: s.state.alerts.map((/** @type {any} */ r) => view(s, r, v, t)) };
}

/**
 * What the signal of a rule says now, as a person would, in the visitor's language (`value_text`): the names and the
 * drive's limit from the recorded English one, the numbers those that move here. Null for a signal the service has no
 * words for. @param {DemoService} s @param {string} signal @param {number | undefined} value
 */
function valueText(s, signal, value) {
  const was = s.recorded['/api/alerts'].is.alerts.find((/** @type {any} */ r) => r.signal === signal)?.value_text;
  if (typeof was !== 'string' || value === undefined) return null;
  const w = words().alerts, say = (/** @type {string} */ text, /** @type {Record<string, string>} */ parts) => text.replace(/\{(\w+)\}/g, (_, k) => parts[k] ?? '');
  const name = was.slice(0, was.lastIndexOf(', ')), said = (/** @type {number} */ n, /** @type {string} */ unit) => `${fmtNum(n, 1)} ${unit}`;
  if (signal === 'gpu.pin_current_max') return say(w.pin, { pin: /\d+/.exec(name)?.[0] ?? '', value: said(value, 'A') });
  if (signal === 'gpu.pins_idle') return say(w.pins, { n: /\d+/.exec(was)?.[0] ?? '' });
  if (signal === 'disk.fault') return w.drives;
  if (signal === 'disk.temp_load') { const limit = Number(/([\d.]+) °C$/.exec(was)?.[1]); return say(w.ofLimit, { name, value: said(Math.round((value * limit) / 100), '°C'), limit: said(limit, '°C') }); }
  return `${name}, ${said(value, '%')}`;
}

/** @param {DemoService} s @param {any} r @param {Record<string, number>} v @param {number} t */
function view(s, r, v, t) {
  const d = s.alerted.get(r.id), sig = s.catalog.find((x) => x.name === r.signal), since = d?.on ?? d?.holds ?? null;
  return {
    ...r, title: r.name, error: null, text: d?.text ?? null, since_s: since === null ? null : Math.round(t - since), state: !r.enabled ? 'off' : d?.on != null ? 'on' : d?.holds != null ? 'waiting' : 'ok',
    ...(r.signal ? { signal_name: sig?.description ?? r.signal, unit: sig?.unit ?? '', value: v[r.signal] ?? null, value_text: valueText(s, r.signal, v[r.signal]) } : {}),
  };
}

/** Adds, changes or removes a rule. @param {DemoService} s @param {string | null} id @param {any} body  Null: away with it. */
export function setAlert(s, id, body) {
  const list = s.state.alerts, old = list.find((/** @type {any} */ r) => r.id === id);
  if (id !== null && !old) throw s.refuse(404, 'there is no such alert');
  const was = old && s.alerted.get(old.id);
  if (was) { if (was.on !== null) end(s, old, was); s.alerted.set(old.id, quiet(was.edits + 1)); }
  if (body === null) { s.state.alerts = list.filter((/** @type {any} */ r) => r !== old); s.changed(); return { ok: true }; }
  const known = Object.fromEntries(Object.entries(body).filter(([k]) => k in FIELDS));
  const r = { ...clone(FIELDS), ...known, id: old?.id ?? `a${1 + Math.max(0, ...list.map((/** @type {any} */ x) => Number(x.id.slice(1))))}` };
  if (!String(r.name).trim() || list.some((/** @type {any} */ x) => x !== old && x.name === r.name)) throw s.refuse(400, 'an alert needs a name of its own');
  if ((r.when === 'above' || r.when === 'below' || r.when === 'lost') && !r.signal) throw s.refuse(400, 'choose what the alert watches');
  Object.assign(r, { for_s: clamp(num(r.for_s), r.power === 'none' ? 0 : 5, 3600), limit: num(r.limit), hysteresis: num(r.hysteresis, 2) });
  s.state.alerts = old ? list.map((/** @type {any} */ x) => (x === old ? r : x)) : [...list, r];
  s.changed();
  return { ok: true, alert: view(s, r, valuesNow(s), s.now()) };
}
