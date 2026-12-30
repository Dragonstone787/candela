// War Thunder's overspeed and over-G warnings on its game page, a panel each: the
// aircraft flown with its limits and how close it is to them, where the warning
// starts (the `overspeed_warning` and `overg_warning` settings) and whether the
// active profile turns the lights red (amber) while it lasts
// (`/api/games/wt/overspeed-warning`, `/api/games/wt/overg-warning`).

import { clamp, isObj, num } from '../lib/util.js';
import { api, apiMaybe, emit, fill, h, on, reportError, store, toast } from '../core.js';
import { badge, fader, formRow, panel, switchInput } from '../ui.js';
import {
  aircraftGLimits, aircraftLimits, limitsSource, overgNow, overgWarningText, overspeedNow, warningText,
} from '../lib/wt-overspeed.js';
import { messages } from '../lib/i18n.js';

const tr = messages('games.warnings', {
  unset: 'Not set up: turning it on adds it',
  unsetIn: 'Not set up in the profile “{profile}”: turning it on adds it',
  on: 'On',
  onIn: 'On in the profile “{profile}”',
  off: 'Off',
  offIn: 'Off in the profile “{profile}”',
  'speed.starts': 'The overspeed warning starts at {share}',
  'g.starts': 'The over-G warning starts at {share}',
  'speed.title': 'Overspeed warning',
  'speed.about': 'Every aircraft has a speed its airframe can’t take. Low down its airspeed limit (IAS) comes first; high up, where the air is thin, a jet like the MiG-21 reaches its Mach limit at a much lower airspeed. The warning watches whichever is nearer.',
  'speed.idle': 'Shows the aircraft you fly and its speed limits while War Thunder runs.',
  'speed.lights': 'Red lights',
  'speed.lightsLabel': 'Red lights while it lasts',
  'speed.changeFailed': 'Couldn’t change the overspeed warning',
  'speed.reactionHelp': 'The lights turn red over every effect while you fly too fast. It is the reaction to “Your aircraft flies too fast” in Lights when things happen; change its colour or animation in ',
  'speed.on': 'The lights turn red while you fly too fast',
  'speed.off': 'The overspeed warning no longer turns the lights red',
  'speed.meter': 'How close to the speed limit',
  'speed.badge': 'Too fast',
  'g.title': 'Over-G warning',
  'g.about': 'Pull (or push) too hard and the wings come off. What they take depends on the aircraft and how heavy it is: with less fuel left it takes more G. Bombs, rockets and missiles aren’t in the game’s telemetry, so a loaded aircraft breaks a little sooner.',
  'g.idle': 'Shows the aircraft you fly and the G its wings take while War Thunder runs.',
  'g.lights': 'Amber lights',
  'g.lightsLabel': 'Amber lights while it lasts',
  'g.changeFailed': 'Couldn’t change the over-G warning',
  'g.reactionHelp': 'The lights turn a steady amber over every effect while you pull too many G. It is the reaction to “Your aircraft pulls too many G” in Lights when things happen; change its colour or animation in ',
  'g.on': 'The lights turn amber while you pull too many G',
  'g.off': 'The over-G warning no longer turns the lights amber',
  'g.meter': 'How close to what the wings take',
  'g.badge': 'Too many G',
  whereTheWarningStarts: 'Where the warning starts',
  warnFrom: 'Warn from',
  lighting: 'Lighting',
  cantSet: 'This service can’t set it here.',
  startFailed: 'Couldn’t save where the warning starts',
  withinItsLimits: 'Within its limits',
  notFlying: 'Not flying an aircraft right now.',
});

/** The range a warning's start can be set to. */
const WARNING_RANGE = [0.5, 1];

/**
 * What one warning panel says and where it reads and saves.
 * @typedef {{
 *   id: 'overspeed' | 'overg', title: string, cls: string, about: string, idle: string,
 *   setting: string, start: number, url: string, event: string, lights: string, lightsLabel: string,
 *   reactionHelp: string, onToast: string, offToast: string, startToast: (share: string) => string, changeFailed: string,
 *   meterLabel: string, badge: string, badgeKind: string,
 *   aircraft: (info: any) => ({ name: string, limits: string | null, warns: boolean, why: string | null } | null),
 *   now: (info: any) => ({ margin: number, text: string } | null),
 *   words: (warning: number) => string,
 * }} WarningSpec
 */

/** @type {WarningSpec} */
const OVERSPEED = {
  id: 'overspeed',
  get title() { return tr('speed.title'); },
  cls: 'os-panel',
  get about() { return tr('speed.about'); },
  get idle() { return tr('speed.idle'); },
  setting: 'overspeed_warning',
  start: 0.95,
  url: '/api/games/wt/overspeed-warning',
  event: 'wt.overspeed',
  get lights() { return tr('speed.lights'); },
  get lightsLabel() { return tr('speed.lightsLabel'); },
  get changeFailed() { return tr('speed.changeFailed'); },
  get reactionHelp() { return tr('speed.reactionHelp'); },
  get onToast() { return tr('speed.on'); },
  get offToast() { return tr('speed.off'); },
  startToast: (share) => tr('speed.starts', { share }),
  get meterLabel() { return tr('speed.meter'); },
  get badge() { return tr('speed.badge'); },
  badgeKind: 'bad',
  aircraft: aircraftLimits,
  now: overspeedNow,
  words: warningText,
};

/** @type {WarningSpec} */
const OVERG = {
  id: 'overg',
  get title() { return tr('g.title'); },
  cls: 'og-panel',
  get about() { return tr('g.about'); },
  get idle() { return tr('g.idle'); },
  setting: 'overg_warning',
  start: 0.9,
  url: '/api/games/wt/overg-warning',
  event: 'wt.overg',
  get lights() { return tr('g.lights'); },
  get lightsLabel() { return tr('g.lightsLabel'); },
  get changeFailed() { return tr('g.changeFailed'); },
  get reactionHelp() { return tr('g.reactionHelp'); },
  get onToast() { return tr('g.on'); },
  get offToast() { return tr('g.off'); },
  startToast: (share) => tr('g.starts', { share }),
  get meterLabel() { return tr('g.meter'); },
  get badge() { return tr('g.badge'); },
  badgeKind: 'warn',
  aircraft: aircraftGLimits,
  now: overgNow,
  words: overgWarningText,
};

/** The overspeed warning's panel. @param {AbortSignal} signal */
export const overspeedPanel = (signal) => warningPanel(signal, OVERSPEED);

/** The over-G warning's panel. @param {AbortSignal} signal */
export const overgPanel = (signal) => warningPanel(signal, OVERG);

/**
 * A warning's panel; `update(game)` takes War Thunder's entry of `GET
 * /api/games` (null while it has none).
 * @param {AbortSignal} signal @param {WarningSpec} spec
 */
function warningPanel(signal, spec) {
  const state = h('span', { class: 'os-state' });
  const p = panel(spec.title, { cls: spec.cls, tools: [state] });
  const aircraftEl = h('p', { class: 'os-aircraft' });
  const why = h('p', { class: 'help', hidden: true });
  const bar = h('span', { class: 'os-bar' });
  const mark = h('span', { class: 'os-mark', title: tr('whereTheWarningStarts') });
  const meter = h('div', { class: 'os-meter', role: 'meter', 'aria-label': spec.meterLabel, 'aria-valuemin': '0', 'aria-valuemax': '100' }, bar, mark);
  const speeds = h('p', { class: 'help os-speeds' });
  const liveBox = h('div', { class: 'os-live', hidden: true }, meter, speeds);

  let warning = spec.start;
  const placeMark = (v) => { mark.style.left = `${clamp(v, 0, 1) * 100}%`; };
  const thresholdHelp = h('p', { class: 'help' }, spec.words(warning));
  const margin = fader({
    value: warning, min: WARNING_RANGE[0], max: WARNING_RANGE[1], step: 0.01, percent: true, label: tr('warnFrom'),
    onInput: (v) => { thresholdHelp.textContent = spec.words(v); placeMark(v); },
    onCommit: (v) => saveWarning(v),
  });
  const marginRow = formRow(tr('warnFrom'), h('div', { class: 'stack' }, margin.el, thresholdHelp));

  /** The active profile's reactions to the warning's state (`spec.url`). */
  let reaction = null;
  const reactionText = h('span', {});
  const reactionSwitch = switchInput({ checked: false, label: spec.lightsLabel, onChange: (v, input) => setReaction(v, input) });
  const reactionRow = formRow(spec.lights, h('div', { class: 'stack' },
    h('label', { class: 'switch-row' }, reactionSwitch, reactionText),
    h('p', { class: 'help' }, spec.reactionHelp, h('a', { href: `#/lighting/reaction/${spec.event}` }, tr('lighting')), '.')));

  const form = h('div', { class: 'form' }, marginRow, reactionRow);
  const source = h('p', { class: 'help os-source' });
  p.body.append(h('p', { class: 'ggame-about' }, spec.about), aircraftEl, why, liveBox, form, source);

  function showReaction() {
    const r = reaction;
    reactionSwitch.disabled = !r;
    if (!r) { reactionText.textContent = tr('cantSet'); return; }
    const n = num(r.reactions);
    const on = num(r.enabled) > 0;
    reactionSwitch.checked = on;
    const is = n === 0 ? 'unset' : on ? 'on' : 'off';
    reactionText.textContent = r.profile ? tr(`${is}In`, { profile: r.profile }) : tr(is);
  }

  async function loadReaction() {
    try { reaction = await apiMaybe(spec.url); } catch { reaction = null; }
    if (signal.aborted) return;
    showReaction();
  }

  async function setReaction(on, input) {
    input.setAttribute('aria-disabled', 'true');
    try {
      reaction = await api.put(spec.url, { enabled: on });
      // The page's list of reactions (Lights when things happen) shows it too.
      emit('reactions-changed', { from: spec.id, profile: reaction?.profile });
      toast(on ? spec.onToast : spec.offToast, { kind: 'ok', timeout: 2200 });
    } catch (e) {
      reportError(e, spec.changeFailed);
    } finally {
      input.removeAttribute('aria-disabled');
      showReaction();
    }
  }

  async function loadWarning() {
    let settings;
    try { settings = await api.get('/api/settings'); } catch { return; }
    if (signal.aborted) return;
    const v = settings?.games?.war_thunder?.[spec.setting];
    const known = typeof v === 'number' && Number.isFinite(v);
    for (const el of marginRow) el.hidden = !known;
    if (!known) return;
    warning = v;
    margin.set(v);
    thresholdHelp.textContent = spec.words(v);
    placeMark(v);
  }

  async function saveWarning(v) {
    const value = Math.round(v * 100) / 100;
    try {
      await api.patch('/api/settings', { games: { war_thunder: { [spec.setting]: value } } });
      warning = value;
      toast(spec.startToast(`${Math.round(value * 100)} %`), { kind: 'ok', timeout: 2200 });
    } catch (e) {
      reportError(e, tr('startFailed'));
      margin.set(warning);
      thresholdHelp.textContent = spec.words(warning);
    }
    placeMark(warning);
  }

  /** The active profile the lights were last looked up for (undefined: not yet). @type {string | null | undefined} */
  let profileSeen;
  /** @param {any} game  War Thunder's entry of `GET /api/games`, or null */
  function update(game) {
    const st = isObj(game?.status) ? game.status : {};
    const info = isObj(st.info) ? st.info : null;
    const a = st.running ? spec.aircraft(info) : null;
    const now = a?.warns ? spec.now(info) : null;
    const on = !!info?.[spec.id]?.on;
    fill(state, on ? badge(spec.badge, spec.badgeKind) : now ? badge(tr('withinItsLimits'), 'ok', { plain: true }) : null);
    if (!st.running) aircraftEl.textContent = spec.idle;
    else if (!a) aircraftEl.textContent = tr('notFlying');
    else fill(aircraftEl, h('strong', {}, a.name), a.limits ? `: ${a.limits}` : '');
    why.hidden = !a?.why;
    why.textContent = a?.why || '';
    liveBox.hidden = !now;
    if (now) {
      const pct = Math.round(now.margin * 100);
      bar.style.width = `${clamp(now.margin, 0, 1) * 100}%`;
      meter.classList.toggle('on', on);
      meter.setAttribute('aria-valuenow', String(pct));
      meter.setAttribute('aria-valuetext', now.text);
      speeds.textContent = now.text;
    }
    placeMark(warning);
    source.textContent = limitsSource(info, spec.id === 'overg');
    // The warning belongs to the active profile: look again when another one runs.
    const profile = store.status?.active_profile || store.profile.active || null;
    if (profile !== profileSeen) { profileSeen = profile; loadReaction(); }
  }
  // A change in the list of reactions on the page may be this one's.
  on('reactions-changed', (/** @type {any} */ d) => { if (d?.from !== spec.id) loadReaction(); }, signal);
  loadWarning();
  update(null);
  return { el: p.el, update };
}
