// @ts-check
// A device's Settings and About tabs (docs/develop/website.md, "The pages"). Settings is
// one column of rows of at most 760 px (devices.css), under quiet headings, a
// hairline between rows and no card per group, in a fixed order: Light (colour
// balance, one row that opens its three gains; game effects; its look while
// the PC sleeps; what it does while another lighting program runs, and a
// memory kit's sticks, each lit by Candela or left to another program), Driver
// options, and last Colours sent (the output curve, dithering and the driver's
// output options). The name, brightness and power switch are in the page's
// header. About, on the Settings page's patterns (cards of rows flowing into
// columns of 520 to 880 px): what Candela does with it and
// never does (its screen's too), the facts the header doesn't have (product,
// firmware, update rate), its driver and module, and the details a bug report
// needs, with the one Copy diagnostics.

import { CdElement, icon } from '../../base/element.js';
import { html, nothing } from '../../base/lit.js';
import { api, apiMaybe, loadDevices, loadSupported, reportError, store } from '../../core.js';
import { isExperimental, optionGroup, optionsIn, patchDevice } from '../../data.js';
import { firmware, firmwareLink } from '../../firmware.js';
import { cachedDrawing, highlight } from '../../drawings.js';
import { optionText } from '../../lib/device-words.js';
import { deviceError, handToOf, litByKey, litByParts, outputCurveBody, outputCurveOf, vidPidOf } from '../../lib/devices.js';
import { fmtFixed, fmtNum, humanize } from '../../lib/format.js';
import { formatNumber, language, messages } from '../../lib/i18n.js';
import { modulesHref } from '../../lib/hardware.js';
import { clone, debounce, enc, isObj, num, uid } from '../../lib/util.js';
import { onThisPc, thisPcOnly } from '../../shell.js';
import { toast } from '../../kit/toast.js';
import { optionRows } from '../../editors/options.js';
import { sleepLookRows } from '../../editors/sleep-look.js';
import { isNetLight, netLightSection } from '../netlights.js';
import '../../kit/button.js';
import '../../kit/card.js';
import '../../kit/display.js';
import '../../kit/layout.js';
import '../../kit/number.js';
import { privateText } from '../../kit/secret.js';
import '../../kit/segmented.js';
import '../../kit/setting-row.js';
import '../../kit/slider.js';
import '../../kit/switch.js';
import { isLit, promises, radioPlayback, stillOnly, updateRate } from './model.js';
import { lcdCapabilityTexts, lcdDetailRows } from '../screens.js';
import { setHandTo } from './handback.js';
import '../../kit/select.js';

const tr = messages('devices.settings', {
  copyFailed: 'Couldn’t copy: select the text and copy it yourself',
  'curve.srgbText': 'Like a monitor (the default).',
  'curve.linear': 'Linear',
  'curve.linearText': 'For LEDs: deeper colours, darker mid-tones.',
  'curve.custom': 'Custom gamma',
  'curve.customText': 'A gamma from 1.0 to 3.0: 2.2 is close to sRGB.',
  calFailed: 'Couldn’t save the calibration',
  reactionsFailed: 'Couldn\'t change game effects for {name}',
  curveSaid: '{name}: {what}',
  curveFailed: 'Couldn\'t change how {name} gets its colours',
  white6: 'White for 6 seconds',
  whiteFailed: 'Couldn\'t show white',
  red: 'Red',
  green: 'Green',
  blue: 'Blue',
  balance: 'Colour balance',
  balanceText: 'Evens out a device that looks tinted next to the others',
  balanceSame: 'Not changed',
  balanceNow: 'Red {red} % · Green {green} % · Blue {blue} %',
  balanceHelp: 'Show white lights it white for a few seconds, to compare it with the others. Each gain scales its red, green or blue.',
  showWhite: 'Show white',
  reset: 'Reset',
  games: 'Game effects',
  gamesText: 'Flashes from game events light it too',
  gamesHelp: 'Kills, hits and deaths, and the lighting games send themselves (Razer Chroma, Logitech and others), in every profile.',
  gamesOn: 'Game effects on {name}',
  curve: 'Output curve',
  curveHelp: 'Candela mixes light as light does, then turns it into the values the device gets. sRGB sends them as for a monitor; LEDs driven by PWM often look truer with Linear, or with a gamma of your choice.',
  gammaSaid: 'gamma {gamma}',
  curveOutput: '{curve} output',
  gamma: 'Gamma',
  dither: 'Smooth dim colours',
  ditherText: 'So slow fades and dim colours don’t step',
  ditherHelp: 'Dithering: it alternates between neighbouring levels each frame. The service keeps drawing at full rate while it is on, so it uses a little more CPU.',
  ditherOn: 'Smooth dim colours on {name}',
  dithered: 'dim colours smoothed',
  noDither: 'no dithering',
  handToSticks: { one: '{name}: {n} stick to {app} while it runs', other: '{name}: {n} sticks to {app} while it runs' },
  handToApp: '{name}: to {app} while it runs',
  keeps: '{name}: Candela keeps it',
  litByFailed: 'Couldn\'t change who lights {name}',
  keep: 'Keep it',
  handTo: 'Hand it to {app}',
  someSticks: 'Some sticks to {app}',
  whole: 'While {app} runs, Candela hands it over, and takes it back when {app} closes.',
  parts: 'While {app} runs, the sticks set below go to it; Candela keeps the others.',
  whileOther: 'While another program runs',
  whileHelp: 'Saved. Candela only takes back what it handed over itself: what you hand back stays handed back. Taken back by hand, it stays with Candela until {app} closes.',
  whileHelpAny: 'Saved. Candela only takes back what it handed over itself: what you hand back stays handed back. Taken back by hand, it stays with Candela until the program closes.',
  whileHelpKeep: 'If another program drives it too, both send colours and it flickers. Saved. Candela only takes back what it handed over itself: what you hand back stays handed back. Taken back by hand, it stays with Candela until {app} closes.',
  whileHelpKeepAny: 'If another program drives it too, both send colours and it flickers. Saved. Candela only takes back what it handed over itself: what you hand back stays handed back. Taken back by hand, it stays with Candela until the program closes.',
  whileLabel: '{name} while another program runs',
  leftTo: 'Left to {app} while it runs; lit by Candela otherwise.',
  leftToNow: 'Left to {app} while it runs; lit by Candela otherwise. {app} runs now.',
  leftOther: 'Left to another program: Candela sends it nothing.',
  slotHelp: 'It keeps its slot and its zone on the layout.',
  litCandela: 'Lit by Candela',
  litOther: 'Left to another program',
  litApp: '{app} while it runs',
  whoLights: 'Who lights {name}',
  onlyHere: 'This can only be changed on the PC Candela runs on.',
  driverOnlyHere: 'Driver options can only be changed on the PC Candela runs on.',
  theseOnlyHere: 'These can only be changed on the PC Candela runs on.',
  light: 'Light',
  colours: 'Colours sent',
  driverOptions: 'Driver options',
  keptByDriver: 'kept by the driver',
  nothing: 'Nothing to set',
  nothingText: '{name} has no settings of its own. Its name and power are in the header above.',
  copyFact: 'Copy {what}',
  factCopied: '{what} copied',
  framesSent: 'Frames sent',
  measured: 'Measured rate',
  measuredText: 'min {min} · avg {avg} · max {max} a second',
  perUpdate: 'Time per update',
  perUpdateText: '{ms} ms on average',
  perUpdateMax: '{ms} ms on average, longest {max} ms',
  notSent: 'Not sent',
  notSentText: '{n} frames a second, because nothing changed',
  radio: 'Over the radio',
  radioLoop: 'a loop of {frames} frames at {fps} a second',
  radioLive: 'live, {fps} uploads a second',
  radioLiveWhy: 'live, {fps} uploads a second (not a loop: {reason})',
  reconnected: 'Reconnected',
  times: { one: '{n} time', other: '{n} times' },
  crashes: 'Driver crashes',
  crashesText: { one: '{n} crash, caught', other: '{n} crashes, caught' },
  lastError: 'Last error',
  screenDoes: 'Shows the picture you choose on its screen.',
  screenNever: 'Never updates its firmware.',
  customHardware: 'Custom hardware',
  builtIn: 'Built into Candela',
  product: 'Product',
  firmware: 'Firmware',
  updateRate: 'Update rate',
  id: 'Id',
  hardwareName: 'Hardware name',
  location: 'Location',
  serial: 'Serial',
  does: 'What Candela does with it',
  facts: 'Facts',
  driver: 'Driver',
  experimental: 'Experimental',
  stable: 'Stable',
  makersDriver: 'From its manufacturer',
  module: 'Module',
  expNote: 'Not yet tested on this exact hardware. If it behaves oddly, turn it off and power it off and on again.',
  expScreen: 'Its screen’s driver is experimental: not yet tested on real hardware. If the screen behaves oddly, turn it off on its Screen tab and cut its power once.',
  report: 'For a bug report',
  idsTimings: 'Ids and timings',
  copyDiag: 'Copy diagnostics',
  diagCopied: 'Diagnostics copied',
  diagFailed: 'Couldn’t copy the diagnostics',
  network: 'On the network',
});

/** Copies `text`, and says so. @param {string} text @param {string} done */
export async function copy(text, done) {
  let ok;
  try {
    await navigator.clipboard.writeText(text);
    ok = true;
  } catch {
    // Without the clipboard API (a page from another computer over http).
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.append(ta);
    ta.select();
    try { ok = document.execCommand('copy'); } catch { ok = false; }
    ta.remove();
  }
  toast(ok ? done : tr('copyFailed'), { kind: ok ? 'ok' : 'error', timeout: ok ? 1600 : undefined });
}

/** The cards of a tab, flowing into columns of at least 520 px. @param {unknown} content */
const cards = (content) => html`<cd-grid pack min="520px" class="dv-cards">${content}</cd-grid>`;
/** A card of setting rows. @param {string} heading @param {unknown} rows @param {{ hint?: string, actions?: unknown, part?: string }} [o] */
const card = (heading, rows, { hint = '', actions = null, part = 'card' } = {}) => html`<cd-card flush level="3" data-part=${part}
  heading=${heading} hint=${hint} .actions=${actions}>${rows}</cd-card>`;

/** A group of Settings' rows under a quiet heading. @param {string} heading @param {unknown} rows @param {{ hint?: string, part: string }} o */
const group = (heading, rows, { hint = '', part }) => html`<section class="dv-group" data-part=${part}>
  <div class="dv-group-head"><h3>${heading}</h3>${hint ? html`<span class="hint">${hint}</span>` : nothing}</div>
  <div class="dv-group-rows">${rows}</div></section>`;

const OUTPUT_CURVES = [
  { value: 'srgb', label: 'sRGB', desc: tr('curve.srgbText') },
  { value: 'linear', label: tr('curve.linear'), desc: tr('curve.linearText') },
  { value: 'custom', label: tr('curve.custom'), desc: tr('curve.customText') },
];

/** Settings: the device's own settings, not its name or power (the header has those). */
export class CdDeviceSettings extends CdElement {
  static properties = {
    device: { attribute: false },
    cal: { state: true },
    curve: { state: true },
    states: { state: true },
    balanceOpen: { state: true },
  };

  /** The id of the colour balance's gains, which its row's button opens. */
  #balanceId = uid('dv-balance');

  constructor() {
    super();
    /** @type {any} */
    this.device = null;
    /** Whether the colour balance shows its three gains. */
    this.balanceOpen = false;
    /** @type {{ brightness: number, balance: number[] } | null} */
    this.cal = null;
    /** @type {{ kind: string, gamma: number, dither: boolean } | null} */
    this.curve = null;
    /** A row's save state: saving, saved, failed. @type {Record<string, string>} */
    this.states = {};
    this.forId = '';
    this.domKey = '';
    /** @type {{ sleep: HTMLElement[], driver: unknown, output: unknown } | null} */
    this.dom = null;
    this.saveCal = debounce(() => this.#sendCal(), 200);
  }

  willUpdate() {
    const d = this.device;
    if (!d || d.id === this.forId) return;
    this.forId = d.id;
    this.cal = {
      brightness: num(d.calibration?.brightness, 1),
      balance: Array.isArray(d.calibration?.balance) ? d.calibration.balance.map((/** @type {any} */ v) => num(v, 1)) : [1, 1, 1],
    };
    this.curve = { ...outputCurveOf(d.output) };
  }

  disconnectedCallback() {
    this.saveCal.flush?.();
    super.disconnectedCallback();
  }

  /** @param {string} key @param {string} state */
  #mark(key, state) {
    this.states = { ...this.states, [key]: state };
    if (state === 'saved') setTimeout(() => { if (this.states[key] === 'saved') this.states = { ...this.states, [key]: '' }; }, 1600);
  }

  async #sendCal() {
    const d = this.device;
    if (!d || !this.cal) return;
    // The brightness is the header's: sent as it is now, not as it was when the tab opened.
    this.cal = { ...this.cal, brightness: num(d.calibration?.brightness, 1) };
    this.#mark('cal', 'saving');
    try {
      await patchDevice(d.id, { calibration: clone(this.cal) });
      d.calibration = clone(this.cal);
      this.#mark('cal', 'saved');
    } catch (e) {
      this.#mark('cal', 'failed');
      reportError(e, tr('calFailed'));
    }
  }

  /** @param {Partial<{ brightness: number, balance: number[] }>} patch */
  #setCal(patch) {
    if (!this.cal) return;
    this.cal = { ...this.cal, ...patch };
    this.saveCal();
  }

  async #reactions(/** @type {boolean} */ v) {
    const d = this.device;
    this.#mark('reactions', 'saving');
    try {
      await patchDevice(d.id, { reactions: v });
      d.reactions = v;
      this.#mark('reactions', 'saved');
      this.requestUpdate();
    } catch (e) {
      this.#mark('reactions', 'failed');
      reportError(e, tr('reactionsFailed', { name: d.name }));
      this.requestUpdate();
    }
  }

  /** @param {Partial<{ kind: string, gamma: number, dither: boolean }>} patch @param {string} what */
  async #setCurve(patch, what) {
    const d = this.device;
    const before = this.curve;
    this.curve = { .../** @type {any} */ (this.curve), ...patch };
    this.#mark('curve', 'saving');
    try {
      const body = outputCurveBody(this.curve);
      const res = await patchDevice(d.id, { output: body });
      d.output = isObj(res?.output) ? res.output : body;
      this.#mark('curve', 'saved');
      toast(tr('curveSaid', { name: d.name, what }), { kind: 'ok', timeout: 1800 });
    } catch (e) {
      this.curve = before;
      this.#mark('curve', 'failed');
      reportError(e, tr('curveFailed', { name: d.name }));
    }
  }

  async #white() {
    try {
      await highlight(this.device.id, { ranges: [], fill: '#ffffff', ms: 6000 });
      toast(tr('white6'), { timeout: 2400 });
    } catch (e) { reportError(e, tr('whiteFailed')); }
  }

  /** A click on the colour balance's row, not on its help or its gains, opens or closes them. @param {MouseEvent} e */
  #balanceRow(e) {
    const at = /** @type {Element} */ (e.target);
    if (at.closest('button, a, input, cd-help, .kit-setrow-below')) return;
    this.balanceOpen = !this.balanceOpen;
  }

  /**
   * The rows of the colours it gets: colour balance, one row saying how it is
   * set that opens its three gains in place (its button is the disclosure; a
   * click anywhere on the row does the same), and game effects. Its brightness
   * is in the page's header.
   */
  #lightRows() {
    const d = this.device;
    const cal = /** @type {{ brightness: number, balance: number[] }} */ (this.cal);
    const plain = cal.balance.every((v) => v === 1);
    const names = [tr('red'), tr('green'), tr('blue')];
    const [red, green, blue] = cal.balance.map((v) => Math.round(v * 100));
    const open = this.balanceOpen;
    const id = this.#balanceId;
    return html`
      <cd-setting-row class="dv-balance-row" data-role="balance" heading=${tr('balance')}
        help=${`${tr('balanceText')}. ${tr('balanceHelp')}`}
        state=${this.states.cal || nothing}
        @click=${(/** @type {MouseEvent} */ e) => this.#balanceRow(e)}
        .content=${html`<button type="button" class="dv-balance-btn" aria-expanded=${open ? 'true' : 'false'} aria-controls=${id}
          aria-label=${tr('balance')} aria-describedby=${`${id}-now`} @click=${() => { this.balanceOpen = !open; }}>
          <span class="tnum" id=${`${id}-now`}>${plain ? tr('balanceSame') : tr('balanceNow', { red, green, blue })}</span>${icon('chev', 'chev')}</button>`}
        .below=${html`<div class="dv-balance" id=${id} ?hidden=${!open}>
          ${names.map((n, i) => html`<cd-slider label=${n} percent .value=${cal.balance[i]}
            @input=${(/** @type {any} */ e) => { const b = cal.balance.slice(); b[i] = e.target.value; this.#setCal({ balance: b }); }}></cd-slider>`)}
          <div class="dv-balance-tools">
            ${stillOnly(d) ? nothing : html`<cd-button small icon="sun" label=${tr('showWhite')} ?disabled=${store.features.highlight === false || !d.enabled} @click=${() => this.#white()}></cd-button>`}
            <cd-button small icon="reset" label=${tr('reset')} ?disabled=${plain} @click=${() => { this.#setCal({ brightness: num(d.calibration?.brightness, 1), balance: [1, 1, 1] }); this.saveCal.flush?.(); }}></cd-button>
          </div>
        </div>`}></cd-setting-row>
      <cd-setting-row heading=${tr('games')}
        help=${`${tr('gamesText')}. ${tr('gamesHelp')}`}
        state=${this.states.reactions || nothing}
        .content=${html`<cd-switch label=${tr('gamesOn', { name: d.name })} hide-label ?checked=${d.reactions !== false}
          @change=${(/** @type {any} */ e) => this.#reactions(e.target.checked)}></cd-switch>`}></cd-setting-row>`;
  }

  /** How light becomes the values it gets: the output curve and dithering. */
  #curveRows() {
    const d = this.device;
    const c = /** @type {{ kind: string, gamma: number, dither: boolean }} */ (this.curve);
    const desc = OUTPUT_CURVES.find((x) => x.value === c.kind)?.desc || '';
    return html`
      <cd-setting-row heading=${tr('curve')} state=${this.states.curve || nothing}
        help=${desc ? `${desc} ${tr('curveHelp')}` : tr('curveHelp')}
        .content=${html`<div class="dv-curve">
          <cd-segmented small data-role="output-curve" .options=${OUTPUT_CURVES.map(({ value, label }) => ({ value, label }))} .value=${c.kind}
            @change=${(/** @type {any} */ e) => this.#setCurve({ kind: e.target.value }, e.target.value === 'custom' ? tr('gammaSaid', { gamma: fmtNum(c.gamma, 2) }) : tr('curveOutput', { curve: OUTPUT_CURVES.find((x) => x.value === e.target.value)?.label }))}></cd-segmented>
          ${c.kind === 'custom' ? html`<cd-number label=${tr('gamma')} min="1" max="3" step="0.05" decimals="2" .value=${c.gamma}
            @change=${(/** @type {any} */ e) => this.#setCurve({ gamma: e.target.value }, tr('gammaSaid', { gamma: fmtNum(e.target.value, 2) }))}></cd-number>` : nothing}
        </div>`}></cd-setting-row>
      ${stillOnly(d) ? nothing : html`<cd-setting-row heading=${tr('dither')}
        help=${`${tr('ditherText')}. ${tr('ditherHelp')}`}
        .content=${html`<cd-switch data-role="dither" label=${tr('ditherOn', { name: d.name })} hide-label ?checked=${c.dither}
          @change=${(/** @type {any} */ e) => this.#setCurve({ dither: e.target.checked }, e.target.checked ? tr('dithered') : tr('noDither'))}></cd-switch>`}></cd-setting-row>`}`;
  }

  /** Saves the device's choice for other programs (`PUT …/hand_to`). @param {string} key @param {{ app: string, parts?: string[] }} choice */
  async #handTo(key, choice) {
    const d = this.device;
    this.#mark(key, 'saving');
    const r = await setHandTo(d, choice);
    this.#mark(key, r ? 'saved' : 'failed');
    if (r) {
      toast(choice.app ? (choice.parts?.length ? tr('handToSticks', { name: d.name, n: choice.parts.length, app: choice.app }) : tr('handToApp', { name: d.name, app: choice.app }))
        : tr('keeps', { name: d.name }), { kind: 'ok', timeout: 1800 });
    }
  }

  /**
   * A stick's choice: lit by Candela, left to another program (saved, its "Lit
   * by" option), or left to a program only while that runs (`hand_to.parts`).
   * @param {{ part: string, name: string, option: Record<string, any> }} s
   * @param {string} v  "Candela", "Another program", or "app:<name>"
   */
  async #stick(s, v) {
    const d = this.device;
    const ht = handToOf(d);
    const key = `lit:${s.part}`;
    const mine = ht.app && ht.parts.length ? ht.parts : [];
    const saved = String(s.option.value ?? s.option.default ?? 'Candela');
    if (v.startsWith('app:')) {
      const app = v.slice(4);
      if (saved !== 'Candela' && !(await this.#litBy(s, 'Candela'))) return;
      const parts = (ht.app === app ? mine : []).filter((p) => p !== s.part).concat(s.part);
      await this.#handTo(key, { app, parts });
      return;
    }
    if (v !== saved && !(await this.#litBy(s, v))) return;
    if (mine.includes(s.part)) {
      const rest = mine.filter((p) => p !== s.part);
      await this.#handTo(key, rest.length ? { app: ht.app, parts: rest } : { app: '' });
    } else {
      loadDevices(true).catch(() => {});
    }
  }

  /** Saves a stick's "Lit by". @param {{ part: string, name: string }} s @param {string} v */
  async #litBy(s, v) {
    const d = this.device;
    const key = `lit:${s.part}`;
    this.#mark(key, 'saving');
    try {
      await patchDevice(d.id, { options: { [litByKey(s.part)]: v } });
      this.#mark(key, 'saved');
      return true;
    } catch (e) {
      this.#mark(key, 'failed');
      reportError(e, tr('litByFailed', { name: optionText(s.name) }));
      return false;
    }
  }

  /** What it does while another lighting program runs, and its sticks' "Lit by". */
  #programRows() {
    const d = this.device;
    const ht = handToOf(d);
    const sticks = litByParts(d);
    if (!ht.apps.length && !sticks.length) return null;
    const here = onThisPc();
    const whole = ht.app && !ht.parts.length;
    const value = whole ? `app:${ht.app}` : ht.app ? 'parts' : 'keep';
    const options = [
      { value: 'keep', label: tr('keep') },
      ...ht.apps.map((a) => ({ value: `app:${a}`, label: tr('handTo', { app: a }) })),
      ...(value === 'parts' ? [{ value: 'parts', label: tr('someSticks', { app: ht.app }), disabled: true }] : []),
    ];
    const desc = whole
      ? tr('whole', { app: ht.app })
      : value === 'parts'
        ? tr('parts', { app: ht.app })
        : '';
    const handed = d.handed_back?.by === 'user' || d.handed_back?.by === 'capture';
    const program = ht.apps.length ? html`<cd-setting-row heading=${tr('whileOther')} data-role="hand-to" .description=${desc}
      state=${this.states.handto || nothing}
      help=${value === 'keep' ? (whole ? tr('whileHelpKeep', { app: ht.app }) : tr('whileHelpKeepAny')) : whole ? tr('whileHelp', { app: ht.app }) : tr('whileHelpAny')}
      .content=${html`<cd-select small label=${tr('whileLabel', { name: d.name })} hide-label .options=${options} .value=${value}
        ?disabled=${!here || handed} @change=${(/** @type {any} */ e) => {
          const v = String(e.target.value);
          if (v === value || v === 'parts') return;
          this.#handTo('handto', v === 'keep' ? { app: '' } : { app: v.slice(4) });
        }}></cd-select>`}></cd-setting-row>` : nothing;
    const stickRows = sticks.map((s) => {
      const saved = String(s.option.value ?? s.option.default ?? 'Candela');
      const timed = ht.app && ht.parts.includes(s.part);
      const v = timed ? `app:${ht.app}` : saved === 'Candela' ? 'Candela' : 'Another program';
      const left = ht.left.includes(s.part);
      const words = timed
        ? tr(left ? 'leftToNow' : 'leftTo', { app: ht.app })
        : v === 'Candela' ? '' : tr('leftOther');
      const choices = [
        { value: 'Candela', label: tr('litCandela') },
        { value: 'Another program', label: tr('litOther') },
        ...ht.apps.map((a) => ({ value: `app:${a}`, label: tr('litApp', { app: a }) })),
      ];
      return html`<cd-setting-row heading=${optionText(s.name)} data-role="lit-by" data-stick=${s.part} .description=${words}
        help=${v === 'Candela' ? nothing : tr('slotHelp')}
        state=${this.states[`lit:${s.part}`] || nothing}
        .content=${html`<cd-select small label=${tr('whoLights', { name: optionText(s.name) })} hide-label .options=${choices} .value=${v}
          ?disabled=${!here || !!whole} @change=${(/** @type {any} */ e) => { const nv = String(e.target.value); if (nv !== v) this.#stick(s, nv); }}></cd-select>`}></cd-setting-row>`;
    });
    return html`${!here ? html`<cd-note text=${tr('onlyHere')}></cd-note>` : nothing}${program}${stickRows}`;
  }

  /**
   * The rows built with h() (the look while the PC sleeps, the driver's
   * options, its options for sending colours), made again only when what they
   * show changes, so a render for a save state keeps their focus.
   * @param {any} d
   */
  #domRows(d) {
    const key = JSON.stringify([d.id, d.sleep ?? null, d.options ?? null, onThisPc()]);
    if (this.domKey === key && this.dom) return this.dom;
    this.domKey = key;
    const sleep = isLit(d) ? sleepLookRows(d) : [];
    const here = onThisPc();
    /** Option rows in a list, or shown only, off this PC. @param {any[]} opts @param {string} what  what the note says off this PC */
    const list = (opts, what) => {
      if (!opts.length) return null;
      const rows = optionRows(d, opts, () => { loadDevices(true).catch(() => {}); }, patchDevice, { cards: true });
      if (here) return html`${rows}`;
      const box = document.createElement('div');
      box.className = 'set-list';
      box.append(...rows);
      return html`<cd-note text=${what}></cd-note>${thisPcOnly(box)}`;
    };
    const driver = list((Array.isArray(d.options) ? d.options : []).filter((/** @type {any} */ o) => !optionGroup(o)), tr('driverOnlyHere'));
    // Settings that only apply while Candela sends the colours (update rate and similar).
    const output = list(optionsIn(d, 'output'), tr('theseOnlyHere'));
    this.dom = { sleep, driver, output };
    return this.dom;
  }

  render() {
    const d = this.device;
    if (!d || !this.cal) return nothing;
    const lit = isLit(d);
    const { sleep, driver, output } = this.#domRows(d);
    const programs = this.#programRows();
    const curve = lit && d.output !== undefined;
    // In this order on every device; a group it has nothing for is left out.
    const parts = [
      lit || sleep.length || programs ? group(tr('light'), html`${lit ? this.#lightRows() : nothing}${sleep}${programs || nothing}`, { part: 'light' }) : null,
      driver ? group(tr('driverOptions'), driver, { hint: tr('keptByDriver'), part: 'driver' }) : null,
      curve || output ? group(tr('colours'), html`${curve ? this.#curveRows() : nothing}${output || nothing}`, { part: 'curve' }) : null,
    ].filter(Boolean);
    if (!parts.length) {
      return html`<cd-empty heading=${tr('nothing')} text=${tr('nothingText', { name: d.name })}></cd-empty>`;
    }
    return html`<div class="dv-set-rows">${parts}</div>`;
  }
}
customElements.define('cd-device-settings', CdDeviceSettings);

/** The module a device belongs to, once `GET /api/modules` answers. @type {Promise<any[]> | null} */
let modulesP = null;
const modules = () => (modulesP ??= apiMaybe('/api/modules').then((r) => (Array.isArray(r?.modules) ? r.modules : []), () => []));

/**
 * About: what Candela does with the device and never does (its screen's too);
 * the facts the header lacks (its product, firmware and update rate); its
 * driver and module; and, under Details, the ids and timings a bug report
 * needs, with the one Copy diagnostics.
 */
export class CdDeviceAbout extends CdElement {
  static properties = {
    device: { attribute: false },
    lcd: { attribute: false },
    module: { state: true },
    /** Whether the drivers' list was read (or can't be): which are experimental. */
    listed: { state: true },
  };

  constructor() {
    super();
    /** @type {any} */
    this.device = null;
    /** @type {any} */
    this.lcd = null;
    /** @type {any} */
    this.module = undefined;
    this.listed = false;
    this.forId = '';
    this.netFor = '';
    /** @type {HTMLElement | null} */
    this.net = null;
  }

  connectedCallback() {
    super.connectedCallback();
    // 1.4 MB, and only this tab shows any of it.
    const done = () => { this.listed = true; };
    loadSupported().then(done, done);
  }

  willUpdate() {
    const id = this.device?.id || this.lcd?.id;
    if (!id || id === this.forId) return;
    this.forId = id;
    this.module = undefined;
    if (String(this.device?.info?.driver ?? '').startsWith('maker_')) firmware.refresh();
    modules().then((list) => {
      if (this.forId !== id) return;
      this.module = list.find((m) => (m.connected || []).some((/** @type {any} */ c) => c.id === id)) || null;
    });
  }

  /** What a bug report needs, as text, with what the problem report hides hidden by the service (one place for those rules). */
  async maskedDiagnostics() {
    const r = await api.post('/api/report/mask', { text: this.diagnostics() });
    if (typeof r?.text !== 'string') throw new Error('no text');
    return r.text;
  }

  /** What a bug report needs, as text, before it is masked. */
  diagnostics() {
    const d = this.device;
    const l = this.lcd;
    const dr = cachedDrawing(d?.id || l?.id);
    return JSON.stringify({
      device: d || null, lcd: l || null,
      drawing: dr ? { product: dr.product, exact: dr.exact, leds: dr.leds.length, size_mm: dr.size_mm } : null,
      service: store.status?.version, platform: store.status?.platform,
    }, null, 2);
  }

  /** A row of facts. @param {string} k @param {unknown} v @param {string} [copyable] */
  #fact(k, v, copyable = '') {
    return html`<div class="dv-fact"><dt>${k}</dt><dd>${v}${copyable ? html` <cd-button small ghost icon-only icon="copy" label=${tr('copyFact', { what: language() === 'en' ? k.toLowerCase() : k })}
      @click=${() => copy(copyable, tr('factCopied', { what: k }))}></cd-button>` : nothing}</dd></div>`;
  }

  /** The live timings, for a bug report. @param {any} st */
  #timings(st) {
    const rows = [];
    const pb = radioPlayback(st);
    if (typeof st.frames === 'number') rows.push([tr('framesSent'), formatNumber(st.frames)]);
    if (!pb && typeof st.fps_avg === 'number' && st.state === 'running') {
      rows.push([tr('measured'), tr('measuredText', { min: fmtFixed(num(st.fps_min)), avg: fmtFixed(st.fps_avg), max: fmtFixed(num(st.fps_max)) })]);
    }
    if (typeof st.write_ms === 'number' && st.write_ms >= 0.05) {
      rows.push([tr('perUpdate'), typeof st.write_ms_max === 'number' ? tr('perUpdateMax', { ms: fmtFixed(st.write_ms), max: fmtFixed(st.write_ms_max) }) : tr('perUpdateText', { ms: fmtFixed(st.write_ms) })]);
    }
    if (num(st.unchanged) >= 0.5) rows.push([tr('notSent'), tr('notSentText', { n: fmtNum(st.unchanged, 0) })]);
    if (pb) {
      rows.push([tr('radio'), pb.mode === 'loop' ? tr('radioLoop', { frames: num(pb.frames), fps: fmtNum(num(pb.fps), 1) })
        : pb.reason ? tr('radioLiveWhy', { fps: fmtNum(num(pb.fps), 1), reason: pb.reason }) : tr('radioLive', { fps: fmtNum(num(pb.fps), 1) })]);
    }
    if (num(st.reconnects) > 0) rows.push([tr('reconnected'), tr('times', { n: st.reconnects })]);
    if (num(st.panics) > 0) rows.push([tr('crashes'), tr('crashesText', { n: st.panics })]);
    const last = st.last_error || st.error;
    if (last) rows.push([tr('lastError'), deviceError(last)]);
    return rows;
  }

  render() {
    const d = this.device;
    const l = this.lcd;
    if (!d && !l) return nothing;
    const id = String(d?.id || l?.id);
    const info = d?.info || l?.info || {};
    const dr = cachedDrawing(id);
    const st = d?.status || l?.status || {};
    const vp = vidPidOf(id);
    const exp = d ? isExperimental(d) : !!l?.experimental;
    const product = dr?.product?.name && !dr.client ? [dr.product.name, dr.product.variant].filter(Boolean).join(', ') : '';
    const rate = d ? updateRate(d) : null;
    const pr = d ? promises(d) : { does: [tr('screenDoes')], never: [tr('screenNever')] };
    const caps = d?.capabilities || {};
    const notes = [...(Array.isArray(caps.notes) ? caps.notes : []), ...(l ? lcdCapabilityTexts(l) : [])].filter(Boolean);
    const m = this.module;
    // A manufacturer's own package drives it (pages/module-makers.js).
    const maker = String(info.driver || '').startsWith('maker_') ? String(info.driver).slice('maker_'.length) : '';
    const moduleCell = maker ? html`<a href=${modulesHref({ maker })}>${info.vendor || maker}</a>` : m === undefined ? '…' : m ? html`<a href=${`#/modules/${enc(m.id)}`}>${m.name}</a>${(m.adds || []).some((/** @type {string} */ a) => a === 'components' || a === 'rules')
      ? html` · <a href=${`#/modules/${enc(m.id)}/custom`}>${tr('customHardware')}</a>` : nothing}` : tr('builtIn');
    // Only what the header doesn't say (maker, kind, connection, LEDs, state and battery are there).
    const facts = [
      product && product !== d?.name ? this.#fact(tr('product'), product) : null,
      info.firmware ? this.#fact(tr('firmware'), html`${info.firmware}${maker ? firmwareLink(id) : nothing}`) : null,
      rate ? this.#fact(tr('updateRate'), rate.text) : null,
    ].filter(Boolean);
    // Serial numbers, also within the ids.
    const hidden = [info.serial, l?.info?.serial];
    const ids = [
      this.#fact(tr('id'), html`<code>${privateText(id, hidden)}</code>`, id),
      vp ? this.#fact('USB', html`<code>${vp[0]}:${vp[1]}</code>`, `${vp[0]}:${vp[1]}`) : null,
      info.name && info.name !== d?.name ? this.#fact(tr('hardwareName'), info.name, info.name) : null,
      info.location ? this.#fact(tr('location'), html`<code>${isNetLight(d) ? html`<cd-secret label=${tr('location')} .value=${info.location}></cd-secret>` : privateText(info.location, hidden)}</code>`, info.location) : null,
      info.serial ? this.#fact(tr('serial'), html`<code><cd-secret label=${tr('serial')} .value=${info.serial}></cd-secret></code>`, info.serial) : null,
      ...(l ? lcdDetailRows(l, !d).map(([k, v]) => this.#fact(k, html`<code>${privateText(v, hidden)}</code>`, v)) : []),
      ...this.#timings(st).map(([k, v]) => this.#fact(k, privateText(v, hidden))),
    ].filter(Boolean);
    // Built once per device: a render for the live timings keeps its fields.
    if (this.netFor !== id) {
      this.netFor = id;
      this.net = d && isNetLight(d) ? netLightSection(d, { here: onThisPc(), onRemoved: () => { location.hash = '#/devices'; }, onRead: () => { loadDevices(true).catch(() => {}); } }) : null;
    }
    const net = this.net;
    return cards([
      card(tr('does'), html`<div class="dv-promises">
        <ul class="dv-does">${[...pr.does, ...notes].map((t) => html`<li>${privateText(t)}</li>`)}</ul>
        <ul class="dv-never">${pr.never.map((t) => html`<li>${privateText(t)}</li>`)}</ul>
      </div>`, { part: 'promises' }),
      facts.length ? card(tr('facts'), html`<dl class="dv-facts">${facts}</dl>`, { part: 'facts' }) : null,
      card(tr('driver'), html`<dl class="dv-facts">
        ${this.#fact(tr('driver'), html`${maker ? tr('makersDriver') : humanize(info.driver || 'unknown')} ${maker || (d && !this.listed) ? nothing : html`<cd-badge tone=${exp ? 'warn' : 'ok'}>${exp ? tr('experimental') : tr('stable')}</cd-badge>`}`)}
        ${this.#fact(tr('module'), moduleCell)}
      </dl>
      ${exp ? html`<cd-note tone="warn" text=${tr('expNote')}></cd-note>` : nothing}
      ${d && l?.experimental ? html`<cd-note tone="warn" text=${tr('expScreen')}></cd-note>` : nothing}`, { part: 'driver' }),
      card(tr('report'), html`<details class="dv-details" data-part="details">
          <summary>${tr('idsTimings')}</summary>
          <dl class="dv-facts">${ids}</dl>
        </details>`, {
        part: 'report',
        actions: html`<cd-button small icon="copy" label=${tr('copyDiag')} @click=${() => this.maskedDiagnostics().then((text) => copy(text, tr('diagCopied')), (e) => reportError(e, tr('diagFailed')))}></cd-button>`,
      }),
      net ? html`<cd-card level="3" heading=${tr('network')}>${net}</cd-card>` : null,
    ].filter(Boolean));
  }
}
customElements.define('cd-device-about', CdDeviceAbout);
