// "Detect connected devices" (the LED layout tab): what a controller reports about
// what is plugged into it (`POST /api/devices/{id}/detect`), and, for the LED
// channels it can't tell anything about, the setup step by step
// (lib/guided-setup.js): Candela lights LEDs with ordinary colours and asks what the
// user sees. Nothing is written to or saved on the device for it. What is found is
// saved as the manual setup saves it: a channel setup's devices
// (`PUT …/setup`), or a zone's LED count (`POST …/zones/{zone}`).
//
// A port the service can count (`POST …/ports/{port}/count`) is lit through that:
// its first LEDs, dimmed, with nothing saved until the user saves what was found,
// and the light ends by itself when the page goes away. Elsewhere, to light LEDs
// past what a channel has now, the step-by-step setup makes the channel as long as
// it can be while it runs (one strip of the most LEDs the channel takes, or the
// zone at its largest), and sets it back when it ends without saving.

import { clone, enc, isObj, num } from '../lib/util.js';
import { api, btn, busy, fill, h, loadDevices, reportError, store, toast } from '../core.js';
import { note } from '../ui.js';
import { openDialog } from '../kit/dialog.js';
import '../kit/help.js';
import '../kit/number.js';
import { putSetup } from '../data.js';

/** The shared channel setup's kind, and what a Commander PRO's was called before. */
const CHANNEL_KINDS = ['led_channels', 'corsair_channels'];
import { highlight } from '../drawings.js';
import * as G from '../lib/guided-setup.js';
import { messages } from '../lib/i18n.js';
import { zoneName } from '../lib/reading-names.js';

const tr = messages('devices.detect', {
  'fan.nothing': 'Nothing found',
  'fan.fan': 'Fan',
  'fan.three': '3-pin fan (DC)',
  'fan.four': '4-pin fan (PWM)',
  'fan.pump': 'Pump',
  'fan.detecting': 'Still looking after power-up: detect again in a few seconds',
  otherDevice: 'Other device',
  heading: 'Detect connected devices',
  title: 'Find out what is plugged into this controller',
  how: 'How it works',
  unsaved: 'what was found on {name}',
  setBackFailed: 'Couldn\'t set {name} back',
  channel1: 'Channel 1',
  channel2: 'Channel 2',
  zone: 'Zone {i}',
  asking: 'Asking {name} what is plugged into it…',
  looking: 'Looking at {name}…',
  close: 'Close',
  didntSay: '{name} didn\'t say what is plugged into it. ',
  cantTell: '{name} can’t tell what is plugged into it.',
  again: 'Detect again',
  ledChannels: 'LED channels',
  unknownSteps: 'It can’t tell: set it up step by step below',
  unknown: 'It can’t tell what is on it',
  empty: 'Nothing plugged in',
  fans: 'Fans',
  probes: 'Temperature probes',
  connected: 'Connected',
  notConnected: 'Not connected',
  reportedNothing: 'It reported nothing plugged in.',
  isOff: '{name} is turned off: turn it on to light its LEDs.',
  needsNewer: 'Lighting LEDs needs a newer version of the Candela service.',
  stepByStep: 'Set up step by step',
  stepHelp: 'Candela lights the LEDs one device at a time, from the controller outwards, and asks what you see. Only colours are sent: nothing is saved on the controller.',
  notSetUp: 'Nothing set up',
  gettingReady: 'Getting {name} ready…',
  readyFailed: 'Couldn\'t get {name} ready',
  cantLight: 'The LEDs can’t be lit. ',
  whatSeen: 'What do you see?',
  ledsLit: 'LEDs lit',
  matches: 'It all lights, with one white LED on it',
  matchesSub: 'and nothing past it',
  tooMany: 'Light goes on past it, or there’s no white LED on it',
  tooManySub: 'it has fewer LEDs',
  tooFew: 'Part of it stays dark',
  tooFewSub: 'it has more LEDs',
  anyLight: 'Does anything light up?',
  lights: 'Something lights',
  dark: 'Nothing lights',
  elseLight: 'Does anything else light up?',
  darkSub: 'that’s all',
  lightsSub: 'there is more on it',
  nothingOn: 'Nothing is plugged into {name}.',
  doneHelp: 'Each device shows its own colour now, its first LED white. Save to set the channel up with them.',
  emptyHelp: 'Save to leave it empty (the controller keeps its own effect there).',
  takeBack: 'Take back',
  cancel: 'Cancel',
  addAnother: 'Add another device',
  save: 'Save',
  first: 'What is first on {name}, next to the controller?',
  more: 'Something lit after the last device. What is it?',
  next: 'What comes next on {name}?',
  fewerThan: 'Fewer LEDs than {last}: one of these?',
  moreThan: 'More LEDs than {last}: one of these?',
  same: 'Another of the same?',
  orThese: 'Or one of these',
  fansStrips: 'Fans and strips',
  ownLeds: 'LEDs of something else',
  somethingElse: 'Something else',
  howMany: 'How many LEDs does it have?',
  light: 'Light them',
  count: 'Count the LEDs',
  aboutCounting: 'About counting',
  nothingMore: 'Nothing more on it',
  nothingIn: 'Nothing is plugged in',
  hasFewer: 'It has fewer LEDs than {last}.',
  hasMore: 'It has more LEDs than {last}.',
  setUp: '{name} set up: {found}',
  saveFailed: 'Couldn\'t save {name}',
  leds: { one: '{n} LED', other: '{n} LEDs' },
  eachLeds: { one: '{count} × {name} ({n} LED each)', other: '{count} × {name} ({n} LEDs each)' },
  then: ', then ',
  fansN: { one: '{n} fan', other: '{n} fans' },
  ledsNow: { one: '{n} LED set up now', other: '{n} LEDs set up now' },
  foundOn: '{name}: {found}',
  foundAll: '{name}: {found}.',
  nothingYet: '{name}: nothing found yet.',
  lightsNext: 'Candela lights {leds} from where the next device starts; the last of them is white.',
  lightsFirst: 'Candela lights {leds} from where the first device starts; the last of them is white.',
  lightsFrom: { one: 'Candela lights every LED from LED {led} of {name} on, white ({n} question left at most).', other: 'Candela lights every LED from LED {led} of {name} on, white ({n} questions left at most).' },
  lightsAfterLast: 'Candela lights every LED after the last device, white. Anything that lights isn’t set up yet.',
  lightsAfterController: 'Candela lights every LED after the controller, white. Anything that lights isn’t set up yet.',
  noRoom: { one: 'Doesn’t fit: {n} LED left on {name}', other: 'Doesn’t fit: {n} LEDs left on {name}' },
  countingHelp: { one: 'Not sure how many? Candela lights them from a point on and asks whether anything lights ({n} question at most).', other: 'Not sure how many? Candela lights them from a point on and asks whether anything lights ({n} questions at most).' },
  firstLit: { one: 'Candela lights the first LED of {name}, up to the end of this device.', other: 'Candela lights the first {n} LEDs of {name}, up to the end of this device.' },
  cMatches: 'It lights up to its last LED',
  cTooMany: 'Light goes on past it',
  cTooFew: 'Its last LEDs stay dark',
  allLight: 'Does every LED light, to the last one?',
  upTo: { one: 'Candela lights {name} up to LED {led} ({n} question left at most).', other: 'Candela lights {name} up to LED {led} ({n} questions left at most).' },
  allLit: 'All of them light',
  endDark: 'Some at the end stay dark',
  pastLast: 'Does anything light past the last device?',
  allOf: 'Candela lights every LED {name} takes. Anything past the last device isn’t set up yet.',
  allOfFirst: 'Candela lights every LED {name} takes.',
  nothingPast: 'Nothing past it',
  somethingPast: 'Something past it lights',
  litDone: 'The devices found are lit now. Save to set the channel up with them.',
  countingUpTo: { one: 'Not sure how many? Candela lights them up to a point and asks whether all of them light ({n} question at most).', other: 'Not sure how many? Candela lights them up to a point and asks whether all of them light ({n} questions at most).' },
});

/** How long one highlight lasts; it is sent again before it ends. */
const LIT_MS = 10000;
const RELIGHT_MS = 8000;
/** A count light ends two minutes after it was asked for: asked again well before. */
const RECOUNT_MS = 60000;

/** What a fan header found, in words. @type {Record<string, string>} */
const FAN_FOUND = {
  get nothing() { return tr('fan.nothing'); },
  get fan() { return tr('fan.fan'); },
  get three_pin() { return tr('fan.three'); },
  get four_pin() { return tr('fan.four'); },
  get pump() { return tr('fan.pump'); },
  get detecting() { return tr('fan.detecting'); },
};

/** What the user gives a number of LEDs for. */
const ownName = () => tr('otherDevice');

/**
 * Whether device `d` has anything for "Detect connected devices": it reports what
 * is plugged in, or its LED channels are set up step by step.
 * @param {any} d
 */
export function canDetect(d) {
  const det = d?.detection;
  return isObj(det) && (det.reads === true || det.guided === true);
}

/**
 * The "Detect connected devices" button of device `d`; `onChanged` runs after
 * something was saved (or set back).
 * @param {any} d @param {() => void} [onChanged]
 */
export function detectButton(d, onChanged) {
  const b = btn(tr('heading'), () => openDetect(d, onChanged), {
    sm: true, icon: 'search', title: tr('title'),
  });
  b.dataset.role = 'detect';
  return b;
}

/**
 * A channel or zone the step-by-step setup can run on.
 * @typedef {object} Target
 * @property {'channel' | 'zone'} kind  A channel of the device's channel setup, or a zone that takes an LED count.
 * @property {string} name  In the site's words.
 * @property {string} [zone]  A zone's name as the service has it.
 * @property {number} index  The channel's or the zone's.
 * @property {number} max  Most LEDs it takes.
 * @property {G.Kind[]} kinds  The fans and strips it may have (none for a zone: the user gives LED counts).
 * @property {number} now  Its LEDs as set up now.
 * @property {number} maxCount  Most devices one entry of the channel setup repeats.
 * @property {number | null} [countMax]  A port the service counts: the most LEDs it lights.
 */

/**
 * The request that sets a channel or zone back as it was.
 * @typedef {{ method: string, url: string, body: unknown }} Back
 */

/** The count light of port `index` of device `id`. @param {string} id @param {number} index */
const countUrl = (id, index) => `/api/devices/${enc(id)}/ports/${index}/count`;

/** A device's devices in words: "2 × F120 RGB (18 LEDs each), then HUE 2 LED strip 300 mm (10 LEDs)". @param {any[]} list */
function devicesText(list) {
  return list.map((dv) => {
    const n = num(dv.count, 1);
    if (dv.leds == null) return n > 1 ? `${n} × ${dv.name}` : String(dv.name);
    return n > 1 ? tr('eachLeds', { count: n, name: dv.name, n: num(dv.leds) }) : `${dv.name} (${tr('leds', { n: num(dv.leds) })})`;
  }).join(tr('then'));
}

/** A part's name, with the explanation behind its "?". @param {string} name @param {string} help */
const partHead = (name, help) => h('div', { class: 'dlg-part-head' }, h('h3', {}, name, h('cd-help', { label: tr('how'), text: help })));

/** A row of a report: what, what was found, and something to do. */
function row(name, what, ...more) {
  return h('li', { class: 'dt-row' }, h('span', { class: 'dt-name' }, name), h('span', { class: 'dt-what' }, what), ...more);
}

/**
 * Opens "Detect connected devices" for device `d`.
 * @param {any} d @param {() => void} [onChanged]
 */
export function openDetect(d, onChanged) {
  const body = h('div', { class: 'dt' });
  const actions = h('div', { class: 'dt-actions' });
  let closed = false;
  /** The device's zones as last heard (a zone's size changes here). */
  let zonesNow = Array.isArray(d.zones) ? d.zones : [];
  /**
   * The step-by-step setup under way.
   * @type {null | { target: Target, g: G.Guide, base: number, own: number, saved: boolean,
   *   back: Back | null, save: (found: G.Found[]) => Promise<any>, litError: string | null }}
   */
  let run = null;
  /** The count light that is on, to end it. @type {string | null} */
  let counting = null;
  let relight = 0;
  /** Highlights go out one after another, so the last one sent is the one shown. */
  let lighting = Promise.resolve();

  // A page closed halfway: the channel is set back all the same.
  const onHide = () => {
    if (counting) fetch(counting, { method: 'DELETE', keepalive: true }).catch(() => {});
    if (!run || run.saved || !run.back) return;
    const { method, url, body: value } = run.back;
    fetch(url, { method, body: JSON.stringify(value), headers: { 'Content-Type': 'application/json' }, keepalive: true }).catch(() => {});
  };
  window.addEventListener('pagehide', onHide);
  const dlg = openDialog({
    heading: tr('heading'), body, footer: actions, size: 'm', tall: true, cls: 'detect-dlg',
    unsaved: () => (run && !run.saved && run.g.found.length ? tr('unsaved', { name: run.target.name }) : null),
    onClose: () => {
      closed = true;
      window.removeEventListener('pagehide', onHide);
      stopLights();
      if (run && !run.saved) setBack(run);
      run = null;
    },
  });

  /** Lights what the guide's step needs, again before it ends, until the step changes. */
  function showLights() {
    clearInterval(relight);
    if (!run) return;
    const r = run;
    const max = r.target.countMax;
    const url = countUrl(d.id, r.target.index);
    const lit = { ...G.lights(r.g, r.base), ms: LIT_MS };
    const leds = max == null ? 0 : Math.min(max, G.firstLeds(r.g));
    if (max != null) counting = url;
    const ask = () => (max == null ? highlight(d.id, lit) : leds > 0 ? api.post(url, { leds }) : api('DELETE', url));
    const send = () => {
      lighting = lighting.then(ask).then(
        () => { if (r.litError) { r.litError = null; if (run === r) renderGuide(); } },
        (e) => {
          const msg = e?.message || String(e);
          if (r.litError !== msg) { r.litError = msg; if (run === r) renderGuide(false); }
        },
      );
    };
    send();
    relight = setInterval(send, max == null ? RELIGHT_MS : RECOUNT_MS);
  }

  function stopLights() {
    clearInterval(relight);
    relight = 0;
    const url = counting;
    counting = null;
    lighting = lighting.then(() => (url ? api('DELETE', url) : highlight(d.id, { ranges: [], ms: 0 }))).catch(() => {});
  }

  /** Sets a channel or zone back as it was before the step-by-step setup (a counted port has nothing to set back). */
  function setBack(r) {
    if (!r.back) return;
    api(r.back.method, r.back.url, r.back.body).then((res) => {
      if (Array.isArray(res?.zones)) zonesNow = res.zones;
      onChanged?.();
    }, (e) => reportError(e, tr('setBackFailed', { name: r.target.name })));
  }

  /**
   * Where the step-by-step setup can run: each channel of the device's channel
   * setup, or each zone that takes an LED count (an ARGB header).
   * @returns {Promise<Target[]>}
   */
  async function targets() {
    if (d.detection?.guided !== true) return [];
    const [setup, ports] = await Promise.all([
      api.get(`/api/devices/${enc(d.id)}/setup`).catch(() => null),
      api.get(`/api/devices/${enc(d.id)}/ports`).catch(() => null),
    ]);
    /** The ports the service can count, by place, with the most LEDs it lights. */
    const counts = new Map((isObj(ports) && Array.isArray(ports.ports) ? ports.ports : [])
      .filter((p) => isObj(p) && p.count?.can === true && num(p.count.max) > 0).map((p) => [num(p.port), num(p.count.max)]));
    if (isObj(setup) && CHANNEL_KINDS.includes(setup.kind)) {
      const lim = isObj(setup.limits) ? setup.limits : {};
      const names = Array.isArray(lim.channels) && lim.channels.length ? lim.channels : [tr('channel1'), tr('channel2')];
      const per = Array.isArray(lim.limits) ? lim.limits : [];
      const layouts = (Array.isArray(lim.layouts) ? lim.layouts : []).filter((l) => isObj(l) && l.id && num(l.leds) > 0);
      const byId = new Map(layouts.map((l) => [l.id, l]));
      const chans = isObj(setup.value) && Array.isArray(setup.value.channels) ? setup.value.channels : [];
      // Generic parts first, then by maker (as the channel editor lists them).
      const kinds = [...layouts].sort((a, b) => Number(!!b.generic) - Number(!!a.generic) || String(a.vendor || '').localeCompare(String(b.vendor || '')))
        .map((l) => ({ id: String(l.id), name: String(l.name || l.id), leds: num(l.leds) }));
      return names.map((name, i) => ({
        kind: 'channel', name: zoneName(String(name)), zone: String(name), index: i, max: num(per[i]?.max_leds, num(lim.channel_leds, 204)),
        kinds, now: G.entriesLeds(chans[i]?.devices, byId), maxCount: num(lim.max_count, 12), countMax: counts.get(i) ?? null,
      }));
    }
    return zonesNow.flatMap((z, i) => (Array.isArray(z.resizable) && num(z.resizable[1]) > 0
      ? [{ kind: /** @type {const} */ ('zone'), name: zoneName(z.name) || tr('zone', { i: i + 1 }), index: i, max: num(z.resizable[1]), kinds: [], now: num(z.led_count), maxCount: 1 }]
      : []));
  }

  /** The report, and the channels to set up step by step. */
  async function showReport() {
    stopLights();
    run = null;
    fill(body, h('p', { class: 'help' }, d.detection?.reads ? tr('asking', { name: d.name }) : tr('looking', { name: d.name })));
    fill(actions, btn(tr('close'), () => dlg.close()));
    actions.querySelector('button')?.setAttribute('autofocus', '');
    keepFocus();
    const [read, list] = await Promise.all([
      d.detection?.reads
        ? api.post(`/api/devices/${enc(d.id)}/detect`, {}).then((found) => ({ found }), (error) => ({ error }))
        : Promise.resolve(null),
      targets(),
    ]);
    if (closed || run) return;
    const parts = [];
    if (read?.error) {
      parts.push(note([h('strong', {}, tr('didntSay', { name: d.name })), h('span', {}, read.error.message || String(read.error))], 'bad'));
    } else if (read?.found) {
      parts.push(...report(read.found, list.length ? stepByStep(list, true) : null));
    }
    if (list.length && !read?.found) parts.push(stepByStep(list, !!read));
    if (!parts.length) parts.push(note(tr('cantTell', { name: d.name })));
    fill(body, ...parts);
    fill(actions,
      d.detection?.reads ? btn(tr('again'), (e) => busy(/** @type {HTMLButtonElement} */ (e.currentTarget), showReport), { icon: 'search' }) : null,
      btn(tr('close'), () => dlg.close()));
    keepFocus();
  }

  /** The button with the focus was replaced: the focus stays in the dialog. */
  function keepFocus() {
    if (!dlg.dialog?.open || (document.activeElement && document.activeElement !== document.body && document.activeElement !== dlg.dialog)) return;
    /** @type {HTMLElement | null} */ (body.querySelector('.dt-go:not(:disabled)') || actions.querySelector('button:last-of-type'))?.focus();
  }

  /**
   * What the device reported, with `steps` (its LED channels step by step) after
   * the LED channels.
   * @param {any} found @param {HTMLElement | null} steps
   */
  function report(found, steps) {
    const guided = !!steps;
    const out = [];
    const channels = Array.isArray(found.channels) ? found.channels : [];
    const fans = Array.isArray(found.fans) ? found.fans : [];
    const probes = Array.isArray(found.probes) ? found.probes : [];
    if (channels.length) {
      out.push(h('section', { class: 'dt-sec', dataset: { part: 'channels' } }, h('h3', {}, tr('ledChannels')),
        h('ul', { class: 'dt-rows' }, ...channels.map((c) => {
          const devs = Array.isArray(c.devices) ? c.devices : [];
          const leds = c.leds == null ? null : tr('leds', { n: num(c.leds) });
          // A count alone: the LEDs a board keeps for a header, its onboard LEDs.
          if (!c.unknown && !devs.length && num(c.leds) > 0) return row(c.name, leds);
          const what = c.unknown
            ? (guided ? tr('unknownSteps') : tr('unknown'))
            : devs.length ? devicesText(devs) : tr('empty');
          return row(c.name, what, leds && devs.length ? h('span', { class: 'dt-leds tnum' }, leds) : null);
        }))));
    }
    if (steps) out.push(steps);
    if (fans.length) {
      out.push(h('section', { class: 'dt-sec', dataset: { part: 'fans' } }, h('h3', {}, tr('fans')),
        h('ul', { class: 'dt-rows' }, ...fans.map((f) => row(f.name, f.count != null && f.found === 'fan'
          ? tr('fansN', { n: num(f.count) })
          : `${FAN_FOUND[f.found] || f.found}${f.count != null && f.found !== 'nothing' ? ` · ${tr('fansN', { n: num(f.count) })}` : ''}`)))));
    }
    if (probes.length) {
      out.push(h('section', { class: 'dt-sec', dataset: { part: 'probes' } }, h('h3', {}, tr('probes')),
        h('ul', { class: 'dt-rows' }, ...probes.map((p) => row(p.name, p.connected ? tr('connected') : tr('notConnected'))))));
    }
    const notes = Array.isArray(found.notes) ? found.notes : [];
    if (notes.length) out.push(h('div', { class: 'stack' }, ...notes.map((n) => note(String(n)))));
    if (!channels.length && !fans.length && !probes.length) out.unshift(note(tr('reportedNothing')));
    return out;
  }

  /** The channels or zones to set up step by step. @param {Target[]} list @param {boolean} afterReport */
  function stepByStep(list, afterReport) {
    const off = !d.enabled ? tr('isOff', { name: d.name })
      : store.features.highlight === false ? tr('needsNewer') : null;
    return h('section', { class: 'dt-sec', dataset: { part: 'step-by-step' } },
      partHead(tr('stepByStep'), tr('stepHelp')),
      afterReport ? null : h('p', { class: 'help' }, tr('cantTell', { name: d.name })),
      off ? note(off, 'warn') : null,
      h('ul', { class: 'dt-rows' }, ...list.map((t) => row(t.name,
        t.now ? tr('ledsNow', { n: t.now }) : tr('notSetUp'),
        btn(tr('stepByStep'), () => startRun(t), { sm: true, disabled: !!off, class: 'dt-go' })))));
  }

  /** Starts the step-by-step setup of `t`: makes room on it, then asks. @param {Target} t */
  async function startRun(t) {
    fill(body, h('p', { class: 'help' }, tr('gettingReady', { name: t.name })));
    fill(actions);
    let made;
    try {
      made = await makeRoom(t);
    } catch (e) {
      if (closed) return;
      reportError(e, tr('readyFailed', { name: t.name }));
      showReport();
      return;
    }
    run = { target: t, g: G.startGuide(t.countMax != null ? Math.min(t.max, t.countMax) : t.max), base: made.base, own: 10, saved: false, back: made.back, save: made.save, litError: null };
    if (closed) { setBack(run); run = null; return; }
    renderGuide();
  }

  /**
   * Makes `t` as long as it can be, so every LED it may have can be lit, and says
   * where its LEDs start, the request that sets it back, and how to save what was
   * found. A port the service counts is left as it is.
   * @param {Target} t
   * @returns {Promise<{ base: number, back: Back | null, save: (found: G.Found[]) => Promise<any> }>}
   */
  async function makeRoom(t) {
    if (t.kind === 'channel') {
      const setup = await api.get(`/api/devices/${enc(d.id)}/setup`);
      const value = isObj(setup?.value) ? clone(setup.value) : {};
      const lim = isObj(setup?.limits) ? setup.limits : {};
      const byId = new Map((Array.isArray(lim.layouts) ? lim.layouts : []).filter((l) => isObj(l) && l.id).map((l) => [l.id, l]));
      const channels = (Array.isArray(value.channels) ? value.channels : []).map((c) => ({ ...c, devices: Array.isArray(c?.devices) ? c.devices : [] }));
      while (channels.length <= t.index) channels.push({ devices: [] });
      const original = { ...value, channels };
      const base = channels.slice(0, t.index).reduce((n, c) => n + G.entriesLeds(c.devices, byId), 0);
      const withOn = (/** @type {any[]} */ devices) => ({ ...original, channels: channels.map((c, i) => (i === t.index ? { ...c, devices } : c)) });
      const save = (/** @type {G.Found[]} */ found) => putSetup(d.id, withOn(G.setupEntries(found, t.maxCount)));
      if (t.countMax != null) return { base, back: null, save };
      const res = await putSetup(d.id, withOn([{ leds: t.max }]));
      // Where the channel's LEDs start: after every zone before it (a board's own
      // LEDs come first), else after the channels before it.
      const zones = Array.isArray(res?.zones) ? res.zones : [];
      const at = zones.findIndex((z) => z?.name === t.zone);
      if (Array.isArray(res?.zones)) zonesNow = res.zones;
      return {
        base: at >= 0 ? zones.slice(0, at).reduce((n, z) => n + num(z.led_count), 0) : base,
        back: { method: 'PUT', url: `/api/devices/${enc(d.id)}/setup`, body: original },
        save,
      };
    }
    const before = num(zonesNow[t.index]?.led_count);
    const url = `/api/devices/${enc(d.id)}/zones/${t.index}`;
    const res = await api.post(url, { led_count: t.max });
    if (Array.isArray(res?.zones)) zonesNow = res.zones;
    const base = zonesNow.slice(0, t.index).reduce((n, z) => n + num(z.led_count), 0);
    return {
      base,
      back: { method: 'POST', url, body: { led_count: before } },
      save: (found) => api.post(url, { led_count: G.ledsOf(found) }),
    };
  }

  /** Goes to the guide's next state. @param {G.Guide} next */
  function go(next) {
    if (!run || next === run.g) return;
    run.g = next;
    renderGuide();
  }

  /** The step the guide is at. @param {boolean} [relit] */
  function renderGuide(relit = true) {
    if (!run || closed) return;
    const { g, target: t } = run;
    const q = (/** @type {string} */ text) => h('p', { class: 'dt-q', tabindex: '-1' }, text);
    const answers = (/** @type {any[]} */ ...list) => h('div', { class: 'dt-answers' }, ...list);
    const say = (/** @type {string} */ label, /** @type {string} */ sub, /** @type {() => void} */ fn, /** @type {string} */ role) => {
      const b = btn(h('span', { class: 'dt-say' }, h('span', { class: 'dt-say-main' }, label), sub ? h('span', { class: 'dt-say-sub' }, sub) : null), fn, { class: 'dt-answer' });
      b.dataset.answer = role;
      return b;
    };
    const parts = g.step === 'done' ? [] : [
      h('p', { class: 'dt-progress', dataset: { part: 'found' } }, g.found.length ? tr('foundOn', { name: t.name, found: G.foundText(g.found) }) : tr('nothingYet', { name: t.name })),
    ];
    if (run.litError) parts.push(note([h('strong', {}, tr('cantLight')), h('span', {}, run.litError)], 'bad'));
    const first = t.countMax != null;
    if (g.step === 'pick') parts.push(...pickStep(g, t, q));
    else if (g.step === 'check' && g.trying && first) {
      const k = g.trying;
      parts.push(q(tr('whatSeen')), h('p', { class: 'help' }, tr('firstLit', { n: g.at + k.leds, name: t.name })));
      if (k.id === null) {
        parts.push(h('cd-number', { label: tr('ledsLit'), min: 1, max: G.room(g), value: k.leds, onchange: (/** @type {any} */ e) => go(G.setLeds(run.g, e.target.value)) }));
      }
      parts.push(answers(
        say(tr('cMatches'), tr('matchesSub'), () => go(G.answer(run.g, 'matches')), 'matches'),
        say(tr('cTooMany'), tr('tooManySub'), () => go(G.answer(run.g, 'too_many')), 'too_many'),
        say(tr('cTooFew'), tr('tooFewSub'), () => go(G.answer(run.g, 'too_few')), 'too_few')));
    } else if (g.step === 'count' && first) {
      // Lit up to a point: LEDs past it stay dark when there are more.
      parts.push(q(tr('allLight')),
        h('p', { class: 'help' }, tr('upTo', { led: g.at + G.countFrom(g), name: t.name, n: G.countLeft(g) })),
        answers(
          say(tr('allLit'), '', () => go(G.countAnswer(run.g, false)), 'dark'),
          say(tr('endDark'), '', () => go(G.countAnswer(run.g, true)), 'lit')));
    } else if (g.step === 'end' && first) {
      parts.push(q(tr(g.found.length ? 'pastLast' : 'anyLight')),
        h('p', { class: 'help' }, tr(g.found.length ? 'allOf' : 'allOfFirst', { name: t.name })),
        answers(
          say(tr(g.found.length ? 'nothingPast' : 'dark'), tr('darkSub'), () => go(G.endAnswer(run.g, 'nothing')), 'nothing'),
          say(tr(g.found.length ? 'somethingPast' : 'lights'), tr('lightsSub'), () => go(G.endAnswer(run.g, 'something')), 'something')));
    } else if (g.step === 'check' && g.trying) {
      const k = g.trying;
      parts.push(q(tr('whatSeen')),
        h('p', { class: 'help' }, tr(g.found.length ? 'lightsNext' : 'lightsFirst', { leds: `${tr('leds', { n: k.leds })}${k.id === null ? '' : ` (${k.name})`}` })));
      if (k.id === null) {
        parts.push(h('cd-number', { label: tr('ledsLit'), min: 1, max: G.room(g), value: k.leds, onchange: (/** @type {any} */ e) => go(G.setLeds(run.g, e.target.value)) }));
      }
      parts.push(answers(
        say(tr('matches'), tr('matchesSub'), () => go(G.answer(run.g, 'matches')), 'matches'),
        say(tr('tooMany'), tr('tooManySub'), () => go(G.answer(run.g, 'too_many')), 'too_many'),
        say(tr('tooFew'), tr('tooFewSub'), () => go(G.answer(run.g, 'too_few')), 'too_few')));
    } else if (g.step === 'count') {
      parts.push(q(tr('anyLight')),
        h('p', { class: 'help' }, tr('lightsFrom', { led: g.at + G.countFrom(g) + 1, name: t.name, n: G.countLeft(g) })),
        answers(
          say(tr('lights'), '', () => go(G.countAnswer(run.g, true)), 'lit'),
          say(tr('dark'), '', () => go(G.countAnswer(run.g, false)), 'dark')));
    } else if (g.step === 'end') {
      parts.push(q(tr('elseLight')),
        h('p', { class: 'help' }, tr(g.found.length ? 'lightsAfterLast' : 'lightsAfterController')),
        answers(
          say(tr('dark'), tr('darkSub'), () => go(G.endAnswer(run.g, 'nothing')), 'nothing'),
          say(tr('lights'), tr('lightsSub'), () => go(G.endAnswer(run.g, 'something')), 'something')));
    } else if (g.step === 'done') {
      parts.push(q(g.found.length ? tr('foundAll', { name: t.name, found: G.foundText(g.found) }) : tr('nothingOn', { name: t.name })),
        h('p', { class: 'help' }, g.found.length
          ? tr(first ? 'litDone' : 'doneHelp')
          : tr('emptyHelp')));
    }
    fill(body, ...parts);
    const back = btn(tr('takeBack'), () => go(G.undo(run.g)), { disabled: g.step === 'pick' && !g.found.length && !g.hint, class: 'left' });
    back.dataset.role = 'undo';
    fill(actions,
      back,
      btn(tr('cancel'), () => { const r = run; run = null; if (r) setBack(r); showReport(); }),
      g.step === 'done' && G.room(g) > 0 ? btn(tr('addAnother'), () => go(G.goOn(run.g))) : null,
      g.step === 'done' ? btn(tr('save'), (e) => busy(/** @type {HTMLButtonElement} */ (e.currentTarget), save), { primary: true }) : null);
    if (relit) showLights();
    /** @type {HTMLElement | null} */ (body.querySelector('.dt-q'))?.focus();
  }

  /** The pick step: what comes next. @param {G.Guide} g @param {Target} t @param {(text: string) => HTMLElement} q */
  function pickStep(g, t, q) {
    const out = [q(!g.found.length ? tr('first', { name: t.name }) : g.more ? tr('more') : tr('next', { name: t.name }))];
    const { likely, others } = G.suggestions(g, t.kinds);
    const kind = (/** @type {G.Kind} */ k) => {
      const ok = G.fits(g, k);
      const b = btn(`${k.name} · ${tr('leds', { n: k.leds })}`, () => go(G.tryKind(run.g, k)), {
        sm: true, disabled: !ok, title: ok ? null : tr('noRoom', { n: G.room(g), name: t.name }),
      });
      b.dataset.kind = k.id || '';
      return b;
    };
    if (likely.length) {
      out.push(h('div', { class: 'dt-sec' },
        h('h3', {}, g.hint === 'fewer' ? tr('fewerThan', { last: g.last }) : g.hint === 'more' ? tr('moreThan', { last: g.last }) : tr('same')),
        h('div', { class: 'dt-kinds' }, ...likely.map(kind))));
    }
    if (others.length) {
      out.push(h('div', { class: 'dt-sec' }, h('h3', {}, likely.length ? tr('orThese') : tr('fansStrips')), h('div', { class: 'dt-kinds' }, ...others.map(kind))));
    }
    const room = G.room(g);
    run.own = Math.min(Math.max(1, run.own), room || 1);
    const own = h('cd-number', { label: tr('ownLeds'), 'hide-label': true, unit: 'LEDs', min: 1, max: room, value: run.own, onchange: (/** @type {any} */ e) => { if (run) run.own = e.target.value; } });
    out.push(h('div', { class: 'dt-sec' },
      h('h3', {}, t.kinds.length ? tr('somethingElse') : tr('howMany')),
      h('div', { class: 'inline' }, own,
        btn(tr('light'), () => go(G.tryKind(run.g, { id: null, name: ownName(), leds: run.own })), { sm: true, disabled: room < 1 })),
      h('div', { class: 'inline' },
        btn(tr('count'), () => go(G.startCount(run.g)), { sm: true, disabled: room < 1 }),
        h('cd-help', { label: tr('aboutCounting'), text: tr(t.countMax != null ? 'countingUpTo' : 'countingHelp', { n: Math.ceil(Math.log2(room + 1)) }) }),
        btn(g.found.length ? tr('nothingMore') : tr('nothingIn'), () => go(G.nothingMore(run.g)), { sm: true }))));
    if (g.hint) out.splice(1, 0, note(g.hint === 'fewer' ? tr('hasFewer', { last: g.last }) : tr('hasMore', { last: g.last })));
    return out;
  }

  async function save() {
    const r = run;
    if (!r) return;
    try {
      const res = await r.save(r.g.found);
      r.saved = true;
      if (Array.isArray(res?.zones)) zonesNow = res.zones;
      toast(tr('setUp', { name: r.target.name, found: G.foundText(r.g.found) }), { kind: 'ok' });
      onChanged?.();
      loadDevices(true).then(() => { if (Array.isArray(d.zones)) zonesNow = d.zones; }).catch(() => {});
      if (run === r) run = null;
      if (!closed) showReport();
    } catch (e) {
      reportError(e, tr('saveFailed', { name: r.target.name }));
    }
  }

  showReport();
  return dlg;
}
