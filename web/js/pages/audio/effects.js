// @ts-check
// Candela's own effects in a device's settings on the Audio page
// (`/api/micfx`, pages/audio.js): one output's or microphone's, while the Audio
// effects module is installed. Without it the effects' part is one line, what
// the module brings for the device: the page's banner says the module is
// missing, with Install (`install()` here, what the Modules page's does). The
// page asks through it too, for how the effects stand on each device.
//
// The effects' part: the status line (where the effects run, or why they
// don't), then Candela's audio plugin on the device in plain words with its
// buttons ("Use on this device", "Remove from this device", and "Allow unsigned
// audio plugins" with what that means; Windows asks for permission and Windows
// Audio restarts) and what to know (on an output: what skips the effects, and
// how to get the sound back without Candela); then the effects: on or off (an
// output's off is the plugin passing its sound on untouched), a preset, and
// the chain: each stage in the order it runs as a button that says how it is
// set (Off, "Light", "5 bands"), and under them the editor of the stage chosen,
// with its switch and values. A microphone has input gain (with how loud its
// sound arrives, and a warning when it arrives clipped), low cut, click
// removal, noise removal, noise gate (opened by the voice or by the level),
// equaliser, compressor and limiter; an output its equaliser (kit/eq.js),
// compressor, limiter and output gain, within an output's own limits. Every
// change is saved at once, with Undo in its toast, from this PC only; a
// device's settings are kept even where its effects don't run. The page asks
// again every two seconds (once a second while a device's settings are open), and at once when
// it shows again; what it says is lib/micfx.js's.

import { html, live, nothing } from '../../base/lit.js';
import { emit, reportError } from '../../core.js';
import { refreshStatus } from '../../shell.js';
import { api, LONG_TIMEOUT } from '../../lib/api.js';
import { isObj } from '../../lib/util.js';
import { bandsOf } from '../../lib/eq.js';
import { formatNumber, messages } from '../../lib/i18n.js';
import { noiseState, rawMicrophone, strengthName } from '../../lib/audio-apps.js';
import {
  GATE_MODES, NOISE_MODES, PLUGIN_ACTIONS, deviceOf, eqLimits, hostLine, isInstalled,
  limitOf, maxBands, noiseChoices, pluginActions, pluginLines, pluginNotes, pluginShown, presetName, presetsOf, savedOf, settingsAt, stageOn, stageSummary, stagesOf,
  bluetoothText, needsPluginAgain, pluginRuns, serviceAction, signedDb, undoOf, unsignedText, volumeOf, withChange,
} from '../../lib/micfx.js';
import { toast } from '../../kit/toast.js';
import { confirmDialog, poll } from '../../ui.js';
import { icon } from '../../base/element.js';
import '../../kit/button.js';
import '../../kit/display.js';
import '../../kit/eq.js';
import '../../kit/help.js';
import '../../kit/segmented.js';
import '../../kit/slider.js';
import '../../kit/switch.js';
import { olderNote, settingRow } from '../settings/parts.js';
import { here, save } from '../settings/store.js';

/** @typedef {import('../../lib/micfx.js').MicFxValue} MicFxValue */
/** @typedef {import('../../lib/micfx.js').MicFxStage} MicFxStage */
/** @typedef {import('../../lib/micfx.js').MicFxAction} MicFxAction */
/** @typedef {import('../../lib/micfx.js').DeviceKind} DeviceKind */
/** @typedef {import('../../lib/micfx.js').FxDevice} FxDevice */
/** @typedef {import('../../base/lit.js').ReactiveController} ReactiveController */

const t = messages('audio.effects', {
  loading: 'Loading…',
  unmuted: '{name} is unmuted in Windows',
  couldntUnmute: 'Couldn’t unmute {name}: {why}',
  notesHead: 'What to know',
  plugin: 'Audio plugin',
  pluginText: 'The effects reach every app through Candela’s audio plugin on the device. Putting it on or taking it off: Windows asks for your permission, and Windows Audio restarts, so all sound stops for a moment.',
  pluginInput: 'Windows’ “Audio enhancements” must be on for the microphone.',
  pluginOutput: 'Windows’ “Audio enhancements” must be on for the output, which also turns the driver’s own effects back on (such as Nahimic, Sonic Studio, Waves or Dolby): switch those off in their own app if you don’t want them. On outputs the plugin is experimental.',
  enabled: 'Effects on this device',
  enabledText: 'Off, the sound passes untouched.',
  on: 'Effects on for {name}',
  off: 'Effects off for {name}',
  preset: 'Preset',
  presetText: 'Sets every value below; change any of them after.',
  presetSet: 'Preset {name} set',
  presetOn: 'Preset {name} set, effects on',
  custom: 'Your own values.',
  saved: 'Saved presets',
  // The saved presets' heading in the list of presets, under the built-in ones.
  yours: 'Yours',
  customOption: 'Your own values',
  savedText: 'Equalisers and settings imported from other programs (Import from other programs, over the list of devices). Use sets what the preset holds, and turns the effects on; everything else stays as it is.',
  use: 'Use',
  remove: 'Remove',
  savedUsed: 'Saved preset {name} used',
  removeTitle: 'Remove the saved preset {name}?',
  removeText: 'It is only removed from Candela: the program it came from keeps its own file. The devices keep what they are set to.',
  removed: 'Saved preset {name} removed',
  couldntRemove: 'Couldn’t remove the saved preset {name}',
  lowCutHz: 'Low cut frequency',
  lowCutChanged: 'Low cut frequency changed for {name}',
  gateMode: 'Opens on',
  gateOpens: 'Noise gate opens on: {mode}',
  rate: 'Runs where the microphone records at 48 kHz, as Windows does by default.',
  advanced: 'Advanced',
  noiseModel: 'Model and exact reduction',
  equaliser: 'Equaliser of {name}',
  // A value of a stage: "Compressor: Threshold changed for Speakers".
  changed: '{stage}: {value} changed for {name}',
  stageOn: '{stage} on for {name}',
  stageOff: '{stage} off for {name}',
  eqChanged: 'Equaliser: {what}',
  couldntAsk: 'Couldn’t ask about the audio effects: {why}',
  couldntPlugin: 'Candela’s audio plugin didn’t change',
  couldntPluginWhy: 'Candela’s audio plugin didn’t change: {why}',
  moduleOutput: 'For this output: an equaliser, a compressor and a limiter for everything it plays.',
  moduleInput: 'For this microphone: click removal, noise removal, a noise gate, an equaliser, a compressor and a limiter for every app that records it.',
  // The Audio effects module, turned on; {note} is what the service adds to it, a sentence.
  isOn: 'Audio effects is on',
  isOnNote: 'Audio effects is on. {note}',
  couldntTurnOn: 'Couldn’t turn on Audio effects',
  older: 'Candela’s audio effects',
  notListed: '{name} isn’t listed by the audio effects yet.',
  gone: 'Not connected now: its effects are kept for when it is back.',
  chain: 'Effects in the order they run',
  volume: 'Volume',
  volumeInput: 'Louder or quieter before the other effects (the input gain). Turn it up when apps hear you too quietly; if the microphone clips, turn its own level down in Windows first.',
  volumeOutput: 'Louder or quieter, after the other effects (the output gain).',
  volumeSet: 'Volume {db} for {name}',
  auto: 'Auto',
  autoText: 'Candela turns the microphone up or down as you speak, so your voice comes out at the level set; in pauses it stays where it is, so the noise between words isn’t turned up.',
  autoNamed: 'Auto: {text}',
  autoOn: 'Auto volume on for {name}',
  autoOff: 'Auto volume off for {name}',
  target: 'How loud your voice comes out',
  targetSet: 'Voice level {db} for {name}',
  targetLine: 'Auto: how loud your voice comes out.',
  byHandLine: 'By hand: how much louder before the other effects.',
  gainNow: 'Gain now',
  gainNowText: 'Gain now: how far the automatic level turns the microphone up or down at the moment (while an app records).',
  wrongRate: 'Noise removal can’t run: this microphone records at {rate} kHz and it needs 48 kHz. In Windows open Settings › System › Sound, choose this microphone, set Format to 48,000 Hz, then start the app that records again.',
  wrongRateUnknown: 'Noise removal can’t run: this microphone records at a rate other than 48 kHz and it needs 48 kHz. In Windows open Settings › System › Sound, choose this microphone, set Format to 48,000 Hz, then start the app that records again.',
  own: 'Your settings for this device run now.',
  ownText: 'A game profile with a preset for this device runs it while the game is in front, without changing your settings.',
  profileOn: 'A game profile runs {name} now; your settings return after the game, or once you change one.',
  profileText: 'A game profile (Audio › Game profiles) runs the preset {name} on this device while its game is in front. Your settings below stay as they are and run again when it stops applying; changing any of them here ends the profile’s preset on this device.',
  pluginAgain: 'Your effects are kept, but Candela’s plugin isn’t on this device any more: Windows lists it under a new id (another USB port, a new driver, paired again). Use it on this device again.',
  noise: 'Noise removal',
  noiseSet: 'Noise removal: {name}',
  noiseText: 'Takes out steady noise: fans, hum, the room. Low leaves a little of the room, High may make a voice sound processed. All three cost the same. Runs where the microphone records at 48 kHz, as Windows does by default. Lighter on the CPU: Light (RNNoise) in Advanced.',
  noiseNoPlugin: 'Runs once Candela’s plugin is on this microphone.',
  noiseNotHere: 'Runs where Candela’s effects run.',
  health: 'Noise removal: {text}',
  pluginAbout: 'About Candela’s audio plugin on this device',
  nothingToUndo: 'Nothing to undo: those values were changed again since.',
  // The chain's two ends: where the sound comes from and where it goes.
  apps: 'Apps',
  microphone: 'Microphone',
  device: 'Device',
});

/** What stands for the automatic level's gain while it runs none. */
const NO_GAIN = '—';

/** What the audio plugin is and what it needs in Windows. @param {DeviceKind} kind */
const pluginHelp = (kind) => `${t('pluginText')} ${t(kind === 'output' ? 'pluginOutput' : 'pluginInput')}`;

/** The Audio effects module's id (`/api/modules/micfx`). */
const MODULE = 'micfx';

/** How long a plugin job may take: Windows' permission prompt waits for the user, then Windows Audio restarts (up to twice). */
const PLUGIN_TIMEOUT = 300000;

/** A line of the window: a dot in its colour and the text. @param {import('../../lib/micfx.js').MicFxLine} l */
const line = (l) => html`<span class=${`settings-state ${l.kind || ''}`}>${l.text}</span>`;

/**
 * With a preset the effects go on: off, it would be set and nobody would hear it.
 * (Not with one that turns every stage off.)
 * @param {FxDevice} dev @param {string} [preset]
 */
const turnOn = (dev, preset = '') => (dev.enabled || preset === 'off' || preset === 'flat' ? {} : { enabled: true });

/** The key a device is named by in `PATCH /api/micfx` and the plugin's route. @param {DeviceKind} kind */
const keyOf = (kind) => (kind === 'output' ? 'output' : 'microphone');

/**
 * A page's audio effects: asks the service while its element is in the page,
 * gives the device list its chips, and renders a device's effects.
 * @implements {ReactiveController}
 */
export class AudioEffects {
  /**
   * @param {import('../../base/element.js').CdElement & { windowOpen?: () => boolean,
   *   extras?: { noiseStrength: (dev: FxDevice, st: MicFxStage) => unknown } }} host
   */
  constructor(host) {
    this.host = host;
    host.addController(this);
    /** `GET /api/micfx`, or null until it answers (or from an older service). @type {any} */
    this.fx = null;
    /** Why it couldn't be asked. */
    this.error = '';
    /** When to ask again (ms); Infinity with an older service. */
    this.nextAt = 0;
    /** Changes on their way, and how many were sent: an answer asked for before one is left out. */
    this.changing = 0;
    this.sent = 0;
    /** The plugin's job on its way, '' when none. @type {MicFxAction | ''} */
    this.acting = '';
    /** The module is being turned on from a window. */
    this.turningOn = false;
    /** A microphone being unmuted, '' when none. */
    this.unmuting = '';
  }

  hostConnected() {
    // Back in the page (the Audio page opened again): asked at once.
    this.nextAt = 0;
    poll(() => this.#ask(), 500, this.host.life);
  }

  /** Asks again now (a device's page opened). */
  now() {
    this.nextAt = 0;
    this.#ask();
  }

  async #ask() {
    if (Date.now() < this.nextAt) return;
    this.nextAt = Date.now() + 400;
    const sent = this.sent;
    let v;
    try {
      v = await api.get('/api/micfx');
    } catch (e) {
      // An older service has no audio effects: the windows say so.
      if (/** @type {any} */ (e).missing) { this.nextAt = Infinity; this.fx = { missing: true }; this.host.requestUpdate(); return; }
      this.nextAt = Date.now() + 5000;
      this.error = t('couldntAsk', { why: /** @type {any} */ (e).message });
      this.host.requestUpdate();
      return;
    }
    if (!this.host.isConnected) return;
    this.error = '';
    if (!this.changing && sent === this.sent && !this.acting) this.fx = v;
    // Once a second while a device's page shows, every two otherwise; without the
    // module now and then (it may be turned on meanwhile).
    const open = this.host.windowOpen?.() === true;
    this.nextAt = Date.now() + (isInstalled(v) ? (open ? 900 : 1900) : open ? 2000 : 10000);
    this.host.requestUpdate();
  }

  /**
   * Sends a change for a device, its row saying so, and takes the answer; the
   * window shows the change meanwhile, and what was before when it isn't saved.
   * Only the newest change's answer is taken: an older one's, coming after a
   * newer change was made, would show that change undone for a moment.
   * With `undo`, the toast has Undo, which puts back only what this change
   * touched and nothing changed since (`undoOf`): never whole settings over
   * newer changes.
   * @param {DeviceKind} kind @param {string} id @param {string} row  The row's id.
   * @param {Record<string, unknown>} change  What `PATCH /api/micfx` gets besides the device.
   * @param {string} done  The toast once it is saved.
   * @param {boolean} [undo]
   * @param {Record<string, unknown> | null} [undoAlso]  What Undo sends besides the settings it puts back
   *   (a microphone's own gain as it was: the service doesn't keep it in the settings).
   * @returns {Promise<boolean>} Whether it was saved.
   */
  async change(kind, id, row, change, done, undo = true, undoAlso = null) {
    const before = this.fx;
    const was = deviceOf(before, kind, id);
    /** @type {FxDevice | null} */
    let after = null;
    this.fx = withChange(this.fx, kind, id, change);
    this.changing += 1;
    const mine = ++this.sent;
    this.host.requestUpdate();
    const ok = await save(row, async () => {
      const r = await api.patch('/api/micfx', { [keyOf(kind)]: id, ...change });
      after = deviceOf(isObj(r) ? r : this.fx, kind, id);
      if (isObj(r) && mine === this.sent) this.fx = r;
    }, { done, undo: undo ? () => this.#undo(kind, id, row, was, after, done, undoAlso) : undefined });
    if (!ok && mine === this.sent) this.fx = before;
    this.changing -= 1;
    this.host.requestUpdate();
    return ok;
  }

  /**
   * A change's Undo: each value it changed that is still as it left it, back
   * as it was; the effects' switch too. Nothing left to put back: says so.
   * @param {DeviceKind} kind @param {string} id @param {string} row
   * @param {FxDevice | null} was @param {FxDevice | null} after @param {string} done
   * @param {Record<string, unknown> | null} also
   */
  #undo(kind, id, row, was, after, done, also) {
    const now = deviceOf(this.fx, kind, id);
    if (!was || !after || !now) return;
    const settings = undoOf(was.settings, after.settings, now.settings);
    const enabled = was.enabled !== after.enabled && now.enabled === after.enabled ? was.enabled : null;
    if (!settings && enabled === null && !also) {
      toast(t('nothingToUndo'), { timeout: 3000 });
      return;
    }
    this.change(kind, id, row, { ...(settings ? { settings } : {}), ...(enabled === null ? {} : { enabled }), ...(also ?? {}) }, done, false);
  }

  /**
   * Runs one of the plugin's jobs on a device: Windows asks for permission
   * first, and Windows Audio restarts. A toast says how it went; the window
   * shows the plugin's state after it.
   * @param {DeviceKind} kind @param {string} id @param {MicFxAction} action
   */
  async plugin(kind, id, action) {
    this.acting = action;
    this.sent += 1;
    this.host.requestUpdate();
    try {
      const r = await api.post('/api/micfx/plugin', { [keyOf(kind)]: id, action: serviceAction(action) }, { timeout: PLUGIN_TIMEOUT });
      if (isObj(r)) this.fx = r;
      const job = isObj(r?.job) ? r.job : null;
      if (job?.result === 'done') toast(PLUGIN_ACTIONS[action].done, { kind: 'ok' });
      else toast(typeof job?.message === 'string' && job.message ? job.message : t('couldntPlugin'), { kind: 'warn' });
    } catch (e) {
      toast(t('couldntPluginWhy', { why: /** @type {any} */ (e).message }), { kind: 'error' });
    } finally {
      this.acting = '';
      this.nextAt = 0;
      this.host.requestUpdate();
    }
  }

  /**
   * Turns a microphone's own mute switch in Windows off (`PATCH /api/micfx`
   * with `muted`); a toast says how it went.
   * @param {string} id @param {string} name
   */
  async unmute(id, name) {
    if (this.unmuting) return;
    this.unmuting = id;
    this.sent += 1;
    this.host.requestUpdate();
    try {
      const r = await api.patch('/api/micfx', { microphone: id, muted: false });
      if (isObj(r)) this.fx = r;
      toast(t('unmuted', { name }), { kind: 'ok' });
    } catch (e) {
      toast(t('couldntUnmute', { name, why: /** @type {any} */ (e).message }), { kind: 'error' });
    } finally {
      this.unmuting = '';
      this.nextAt = 0;
      this.host.requestUpdate();
    }
  }

  /**
   * Turns the Audio effects module on, as the Modules page does (`PUT
   * /api/modules/micfx`): a toast says so (with the service's first note), the
   * pages that follow the modules hear of it, and the effects are asked for at
   * once, so the device's page shows its effects.
   */
  async turnOn() {
    if (this.turningOn) return;
    this.turningOn = true;
    // An answer asked for before it (the module off) is left out.
    this.sent += 1;
    this.host.requestUpdate();
    try {
      const r = await api.put(`/api/modules/${MODULE}`, { installed: true }, { timeout: LONG_TIMEOUT });
      const notes = (Array.isArray(r?.notes) ? r.notes : []).filter((/** @type {unknown} */ n) => typeof n === 'string' && n);
      toast(notes.length ? t('isOnNote', { note: notes[0] }) : t('isOn'), { kind: 'ok', timeout: notes.length ? 7000 : 3200 });
      emit('modules-changed', { id: MODULE, installed: true });
      refreshStatus().catch(() => {});
    } catch (e) {
      reportError(e, t('couldntTurnOn'));
    } finally {
      this.turningOn = false;
      this.now();
      this.host.requestUpdate();
    }
  }

  /**
   * Removes a saved preset (`DELETE /api/micfx/saved`) once the user agrees.
   * @param {string} name
   */
  async removeSaved(name) {
    const yes = await confirmDialog({ title: t('removeTitle', { name }), message: t('removeText'), confirm: t('remove') });
    if (!yes) return;
    this.sent += 1;
    try {
      const r = await api('DELETE', '/api/micfx/saved', { name });
      if (isObj(r)) this.fx = r;
      toast(t('removed', { name }), { kind: 'ok' });
    } catch (e) {
      reportError(e, t('couldntRemove', { name }));
    } finally {
      this.nextAt = 0;
      this.host.requestUpdate();
    }
  }

  /* ─── A device's effects ─── */

  /**
   * Candela's audio plugin on the device: how it stands, its buttons, what
   * "Allow unsigned audio plugins" means when it is offered, and what to know.
   * Nothing where the effects can't run at all (the status line says why).
   * @param {any} fx @param {DeviceKind} kind @param {FxDevice} dev @param {boolean} off
   */
  #pluginPart(fx, kind, dev, off) {
    if (!pluginShown(fx, dev.plugin)) return nothing;
    const actions = pluginActions(fx, dev.plugin);
    const busy = this.acting !== '' || fx.host?.busy === true;
    const notes = pluginNotes(fx, dev.plugin, kind);
    return settingRow({
      id: 'afx-plugin', heading: t('plugin'), help: pluginHelp(kind), stack: true,
      content: actions.length ? html`<span class="afx-actions">${actions.map((a, i) => html`<cd-button small ?primary=${i === 0 && a !== 'remove'}
        label=${PLUGIN_ACTIONS[a].label} busy-label=${PLUGIN_ACTIONS[a].busy} data-role=${`afx-plugin-${a}`}
        ?disabled=${off || (busy && this.acting !== a)} ?busy=${this.acting === a} @click=${() => this.plugin(kind, dev.id, a)}></cd-button>`)}</span>` : nothing,
      below: html`<div class="afx-plugin">
        ${needsPluginAgain(fx, dev) ? html`<p class="settings-warn" data-role="afx-plugin-again">${t('pluginAgain')}</p>` : nothing}
        <span class="settings-lines" data-role="afx-plugin-state">${pluginLines(fx, dev.plugin, kind, dev.bluetooth).map(line)}</span>
        ${actions.includes('allow_unsigned') ? html`<p data-role="afx-unsigned">${unsignedText()}</p>` : nothing}
        ${notes.length ? html`<details class="afx-advanced afx-notes"><summary>${t('notesHead')}</summary>
          <div class="afx-values">${notes.map((n) => html`<p class="settings-muted" data-role="afx-plugin-note">${n}</p>`)}</div></details>` : nothing}
      </div>`,
    });
  }

  /**
   * The saved presets the device can use, each with Use (it sets what the
   * preset holds, Undo puts back the settings before) and Remove. Nothing
   * while there are none.
   * @param {DeviceKind} kind @param {FxDevice} dev @param {boolean} off
   */
  #saved(kind, dev, off) {
    const list = savedOf(this.fx, kind, dev.id);
    if (!list.length) return nothing;
    return settingRow({
      id: 'afx-saved', heading: t('saved'), help: t('savedText'), stack: true,
      below: html`<ul class="afx-saved" data-role="afx-saved">${list.map((p) => html`<li data-saved=${p.name}>
        <span class="afx-saved-name">${p.name}${p.from ? html`<span class="settings-muted"> · ${p.from}</span>` : nothing}</span>
        <span class="afx-actions">
          <cd-button small label=${t('use')} data-role="afx-saved-use" ?disabled=${off}
            @click=${() => this.change(kind, dev.id, 'afx-saved', { settings: p.settings, ...(p.enabled === null ? turnOn(dev) : { enabled: p.enabled }) },
              t('savedUsed', { name: p.name }))}></cd-button>
          <cd-button small ghost label=${t('remove')} data-role="afx-saved-remove" ?disabled=${off} @click=${() => this.removeSaved(p.name)}></cd-button>
        </span></li>`)}</ul>`,
    });
  }

  /**
   * A value's slider, in its unit. Its change goes alone, Undo puts back the one before.
   * Its value is bound plainly, not with live(): the page renders again with
   * every answer (once or twice a second), and live() would put a slider being
   * dragged back where it was each time.
   * @param {DeviceKind} kind @param {FxDevice} dev @param {MicFxStage} st @param {MicFxValue} val @param {boolean} off
   */
  #slider(kind, dev, st, val, off) {
    const l = limitOf(this.fx, val.limit, kind);
    const at = dev.settings?.[st.key]?.[val.key];
    const path = [st.key, val.key];
    return html`<cd-slider class="afx-value" label=${val.label} min=${l.min} max=${l.max} step=${l.step || nothing} unit=${l.unit}
      .value=${typeof at === 'number' ? at : l.min} ?disabled=${off} data-role=${`afx-${path.join('-')}`}
      @change=${(/** @type {Event} */ e) => this.change(kind, dev.id, st.id, { settings: settingsAt(path, /** @type {any} */ (e.currentTarget).value) },
        t('changed', { stage: st.title, value: val.label, name: dev.name }))}></cd-slider>`;
  }

  /** A stage's switch. @param {DeviceKind} kind @param {FxDevice} dev @param {MicFxStage} st @param {boolean} off */
  #switch(kind, dev, st, off) {
    const on = stageOn(dev.settings, st.key);
    return html`<cd-switch label=${st.title} hide-label data-role=${`afx-${st.key}-on`} .checked=${live(on)} ?disabled=${off}
      @change=${(/** @type {Event} */ e) => {
        const now = /** @type {any} */ (e.currentTarget).checked;
        this.change(kind, dev.id, st.id, { settings: settingsAt([st.key, 'on'], now) }, t(now ? 'stageOn' : 'stageOff', { stage: st.title, name: dev.name }));
      }}></cd-switch>`;
  }

  /** What a stage has under its row. @param {DeviceKind} kind @param {FxDevice} dev @param {MicFxStage} st @param {boolean} off */
  #values(kind, dev, st, off) {
    const s = dev.settings;
    if (st.key === 'low_cut') {
      const hz = Array.isArray(this.fx?.low_cut_hz) ? this.fx.low_cut_hz : [80, 120];
      const was = s.low_cut?.hz ?? 80;
      return html`<div class="afx-values"><cd-segmented small label=${t('lowCutHz')} data-role="afx-low_cut-hz" ?disabled=${off}
        .options=${hz.map((/** @type {number} */ f) => ({ value: String(f), label: `${formatNumber(f)} Hz` }))} .value=${String(was)}
        @change=${(/** @type {Event} */ e) => this.change(kind, dev.id, st.id, { settings: { low_cut: { hz: Number(/** @type {any} */ (e.currentTarget).value) } } },
          t('lowCutChanged', { name: dev.name }))}></cd-segmented></div>`;
    }
    if (st.key === 'gate') {
      const mode = String(s.gate?.mode ?? 'voice');
      return html`<div class="afx-values"><cd-segmented small label=${t('gateMode')} data-role="afx-gate-mode" ?disabled=${off}
        .options=${GATE_MODES} .value=${live(mode)}
        @change=${(/** @type {Event} */ e) => {
          const next = /** @type {any} */ (e.currentTarget).value;
          this.change(kind, dev.id, st.id, { settings: { gate: { mode: next } } },
            t('gateOpens', { mode: GATE_MODES.find((m) => m.value === next)?.label ?? next }));
        }}></cd-segmented>${st.values.map((val) => this.#slider(kind, dev, st, val, off))}</div>`;
    }
    if (st.key === 'eq') {
      const bands = bandsOf(s.eq);
      return html`<cd-eq class="afx-eq" label=${t('equaliser', { name: dev.name })} .bands=${bands} .limits=${eqLimits(this.fx, kind)} max=${maxBands(this.fx)}
        ?off=${!stageOn(s, 'eq')} ?disabled=${off} data-role="afx-eq-editor"
        @change=${(/** @type {CustomEvent} */ e) => this.change(kind, dev.id, st.id, { settings: { eq: { bands: e.detail.bands } } },
          t('eqChanged', { what: e.detail.what }))}></cd-eq>`;
    }
    return html`<div class="afx-values">${st.values.map((val) => this.#slider(kind, dev, st, val, off))}</div>`;
  }

  /**
   * The line that says how a microphone's noise removal stands, always in its
   * place (one line; the whole of it as its title and for screen readers).
   * @param {any} fx @param {FxDevice} dev
   */
  #health(fx, dev) {
    const st = this.#noiseState(fx, dev);
    return html`<span class=${`afx-health settings-state ${st.tone}`} data-role="afx-noise-health" data-tone=${st.tone} title=${st.text}>
      <span aria-hidden="true">${st.short}</span><span class="vh">${t('health', { text: st.text })}</span></span>`;
  }

  /**
   * How a microphone's noise removal stands; on a Bluetooth microphone at
   * another rate, only that it can't run there (the plugin's own words advise
   * 48 kHz, which Windows doesn't offer there).
   * @param {any} fx @param {FxDevice} dev
   */
  #noiseState(fx, dev) {
    const on = dev.enabled && stageOn(dev.settings, 'noise');
    if (on && fx?.host?.available !== true) return { short: t('noiseNotHere'), text: t('noiseNotHere'), tone: /** @type {const} */ ('') };
    if (on && fx?.host?.demo !== true && dev.plugin?.added !== true) return { short: t('noiseNoPlugin'), text: t('noiseNoPlugin'), tone: /** @type {const} */ ('') };
    const health = rawMicrophone(fx, dev.id)?.plugin?.noise_health;
    if (on && dev.bluetooth && isObj(health) && health.problem === 'wrong_rate') return { short: bluetoothText(), text: bluetoothText(), tone: /** @type {const} */ ('warn') };
    return noiseState(health, on);
  }

  /**
   * A stage's row: its switch (noise removal: its strength, or its mode on a
   * service without strengths, and how it stands), and its values under it.
   * With strengths the noise removal's mode and exact reduction wait under
   * Advanced.
   * @param {DeviceKind} kind @param {FxDevice} dev @param {MicFxStage} st @param {boolean} off
   */
  #stage(kind, dev, st, off) {
    const s = dev.settings;
    if (st.key === 'input_gain' && kind === 'input' && volumeOf(this.fx, kind, s).auto !== null) return this.#volume(this.fx, kind, dev, off, st.id, st.text);
    const mode = String(s.noise?.mode ?? 'off');
    const strength = st.key === 'noise' && kind === 'input' ? this.host.extras?.noiseStrength(dev, st) ?? nothing : nothing;
    const modes = html`<cd-segmented small label=${t('noise')} hide-label data-role="afx-noise-mode" .options=${NOISE_MODES} .value=${live(mode)}
      ?disabled=${off} @change=${(/** @type {Event} */ e) => {
        const next = /** @type {any} */ (e.currentTarget).value;
        this.change(kind, dev.id, st.id, { settings: { noise: { mode: next } } }, t('noiseSet', { name: NOISE_MODES.find((m) => m.value === next)?.label ?? next }));
      }}></cd-segmented>`;
    const values = this.#values(kind, dev, st, off);
    const health = st.key === 'noise' && kind === 'input' ? this.#health(this.fx, dev) : '';
    if (strength !== nothing) {
      return settingRow({
        id: st.id, heading: st.title, help: `${st.text} ${t('rate')}`, content: strength, stack: true, description: health,
        below: html`<details class="afx-advanced" data-role="afx-noise-advanced"><summary>${t('advanced')}</summary>
          <div class="afx-values"><span class="nz-label">${t('noiseModel')}</span>${modes}${values}</div></details>`,
      });
    }
    return settingRow({
      id: st.id, heading: st.title, help: st.key === 'noise' ? `${st.text} ${t('rate')}` : st.text || undefined, description: health,
      content: st.key === 'noise' ? modes : this.#switch(kind, dev, st, off), stack: st.key === 'noise' || st.key === 'eq', below: values,
    });
  }

  /**
   * Without the module: one line, what it brings for the device. The page's
   * banner says the module is off and turns it on.
   * @param {DeviceKind} kind
   */
  #module(kind) {
    return html`<div class="afx-window" data-role="afx-no-module">
      <p class="settings-muted">${t(kind === 'output' ? 'moduleOutput' : 'moduleInput')}</p>
    </div>`;
  }

  /**
   * The chain: each stage in the order it runs, as a button that says how it
   * is set and chooses it for the editor under it. A microphone's noise
   * removal that doesn't work says so on its button.
   * @param {DeviceKind} kind @param {FxDevice} dev @param {MicFxStage[]} stages @param {MicFxStage} chosen @param {(key: string) => void} pick
   */
  #chain(kind, dev, stages, chosen, pick) {
    const arrow = icon('chev', 'afx-chain-arrow');
    const noise = kind === 'input' ? this.#noiseState(this.fx, dev) : null;
    return html`<div class="afx-chain" role="group" aria-label=${t('chain')} data-role="afx-chain">
      <span class="afx-chain-io">${t(kind === 'output' ? 'apps' : 'microphone')}</span>
      ${stages.map((st) => {
        const on = stageOn(dev.settings, st.key);
        const bad = st.key === 'noise' && noise?.tone === 'bad';
        return html`${arrow}<button type="button" class=${`afx-stage${on ? '' : ' off'}${bad ? ' bad' : ''}`} aria-pressed=${st.key === chosen.key ? 'true' : 'false'}
          data-stage=${st.key} @click=${() => pick(st.key)}><span class="afx-stage-name">${st.title}</span>
          <span class="afx-stage-value">${(st.key === 'noise' && strengthName(this.fx, dev.id)) || stageSummary(this.fx, kind, dev.settings, st)}</span></button>`;
      })}
      ${arrow}<span class="afx-chain-io">${t(kind === 'output' ? 'device' : 'apps')}</span>
    </div>`;
  }

  /**
   * Candela's audio plugin on the device in one line: how it stands (the
   * demo's or the host's line where it can't be shown), the button it needs
   * now (Use on this device, Allow unsigned audio plugins; Remove waits under
   * Advanced), and "?" with all it says.
   * @param {any} fx @param {DeviceKind} kind @param {FxDevice} dev @param {boolean} off
   */
  #pluginLine(fx, kind, dev, off) {
    if (this.error || !pluginShown(fx, dev.plugin) || fx.host?.demo === true && dev.plugin?.added === true) {
      return html`<p class="settings-lines afx-status" data-role="afx-status">${this.error ? html`<span class="settings-warn">${this.error}</span>` : line(hostLine(fx))}</p>`;
    }
    const again = needsPluginAgain(fx, dev);
    const lines = [...(again ? [{ text: t('pluginAgain'), kind: /** @type {const} */ ('warn') }] : []), ...pluginLines(fx, dev.plugin, kind, dev.bluetooth)];
    const first = lines.find((l) => l.kind === 'warn') ?? lines[0];
    const actions = pluginActions(fx, dev.plugin).filter((a) => a !== 'remove');
    const busy = this.acting !== '' || fx.host?.busy === true;
    const help = [pluginHelp(kind), ...lines.map((l) => l.text),
      ...(actions.includes('allow_unsigned') ? [unsignedText()] : []), ...pluginNotes(fx, dev.plugin, kind)];
    return html`<div class="afx-plugin-line" data-role="afx-plugin-state">
      <span class="afx-plugin-text" title=${first?.text ?? ''}>${first ? line(first) : nothing}</span>
      <cd-help label=${t('pluginAbout')} .text=${help}></cd-help>
      ${actions.map((a, i) => html`<cd-button small ?primary=${i === 0} label=${PLUGIN_ACTIONS[a].label} busy-label=${PLUGIN_ACTIONS[a].busy} data-role=${`afx-plugin-${a}`}
        ?disabled=${off || (busy && this.acting !== a)} ?busy=${this.acting === a} @click=${() => this.plugin(kind, dev.id, a)}></cd-button>`)}
    </div>`;
  }

  /**
   * The volume as one control (`docs/develop/api/audio-effects.md`, "The Volume"): with Auto on (a
   * microphone, where the service has the automatic level) how loud the voice
   * comes out (`input_gain.target_db`), else the gain set (`db`; moved, it turns
   * the gain on); Auto's switch; and the gain the automatic level runs now
   * (`plugin.input_gain_db`) in a place of its own, the same size whatever it
   * says. In Advanced it is the input gain's editor (`id`, `help`: the stage's).
   * @param {any} fx @param {DeviceKind} kind @param {FxDevice} dev @param {boolean} off
   * @param {string} [id] @param {string} [help]
   */
  #volume(fx, kind, dev, off, id = 'afx-volume', help = t(kind === 'output' ? 'volumeOutput' : 'volumeInput')) {
    const vol = volumeOf(fx, kind, dev.settings, dev.plugin);
    const value = vol.auto || vol.on ? vol.value : 0;
    const slider = html`<cd-slider class="afx-volume" label=${t(vol.auto ? 'target' : 'volume')} hide-label min=${vol.limit.min} max=${vol.limit.max}
      step=${vol.limit.step || nothing} unit=${vol.limit.unit} .value=${value} ?disabled=${off} data-role="afx-volume" data-key=${vol.key}
      @change=${(/** @type {Event} */ e) => {
        const next = Number(/** @type {any} */ (e.currentTarget).value);
        this.change(kind, dev.id, id, { settings: { [vol.stage]: { on: true, [vol.key]: next } } },
          t(vol.auto ? 'targetSet' : 'volumeSet', { db: signedDb(next), name: dev.name }));
      }}></cd-slider>`;
    const auto = vol.auto === null ? nothing : html`<span class="afx-auto-line">
      <cd-switch class="afx-auto" label=${t('auto')} data-role="afx-volume-auto" .checked=${live(vol.auto)} ?disabled=${off}
        title=${t('autoText')} @change=${(/** @type {Event} */ e) => {
          const on = /** @type {any} */ (e.currentTarget).checked;
          this.change(kind, dev.id, id, { settings: { [vol.stage]: { on: true, auto: on } } }, t(on ? 'autoOn' : 'autoOff', { name: dev.name }));
        }}></cd-switch>
      <span class=${`afx-gain-now${vol.auto ? '' : ' off'}`} data-role="afx-gain-now" title=${t('gainNowText')} aria-hidden=${vol.auto ? 'false' : 'true'}>
        <span class="afx-gain-now-key">${t('gainNow')}</span><span class="afx-gain-now-value">${vol.now === null ? NO_GAIN : signedDb(vol.now)}</span></span>
    </span>`;
    return settingRow({
      id, heading: t('volume'), stack: true,
      help: [help, ...(vol.auto === null ? [] : [t('targetLine'), t('byHandLine'), t('autoNamed', { text: t('autoText') }), t('gainNowText')])].join(' '),
      content: auto, below: slider,
    });
  }

  /**
   * Noise removal as one control: the service's strengths (Off, Low, Medium,
   * High and any it adds), or its models on a service without them; how it
   * stands under it, in a line that is always there; and, where the
   * microphone doesn't record at 48 kHz, what to do about it.
   * @param {any} fx @param {FxDevice} dev @param {boolean} off
   */
  #noise(fx, dev, off) {
    const nc = noiseChoices(fx, dev.id);
    return settingRow({
      id: 'afx-noise-simple', heading: t('noise'), help: t('noiseText'), stack: true, description: this.#health(fx, dev),
      content: html`<cd-segmented small label=${t('noise')} hide-label data-role="afx-noise-choice" .options=${nc.options} .value=${live(nc.value)} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => {
          const next = String(/** @type {any} */ (e.currentTarget).value);
          const name = nc.options.find((o) => o.value === next)?.label ?? next;
          if (nc.strengths) this.change('input', dev.id, 'afx-noise-simple', { noise_strength: next }, t('noiseSet', { name }));
          else this.change('input', dev.id, 'afx-noise-simple', { settings: { noise: { mode: next } } }, t('noiseSet', { name }));
        }}></cd-segmented>`,
      below: this.#rateNote(fx, dev),
    });
  }

  /**
   * Where the microphone doesn't record at 48 kHz (`wrong_rate`), so the noise
   * remover can't run: said plainly, with what to do in Windows; on a Bluetooth
   * microphone, which Windows never hands over at 48 kHz, only that it can't
   * run there.
   * @param {any} fx @param {FxDevice} dev
   */
  #rateNote(fx, dev) {
    const health = rawMicrophone(fx, dev.id)?.plugin?.noise_health;
    if (!isObj(health) || health.problem !== 'wrong_rate' || !stageOn(dev.settings, 'noise')) return nothing;
    if (dev.bluetooth) return html`<cd-note tone="warn" data-role="afx-noise-rate" text=${bluetoothText()}></cd-note>`;
    const rate = typeof dev.plugin?.rate === 'number' && dev.plugin.rate > 0 ? dev.plugin.rate : null;
    return html`<cd-note tone="bad" data-role="afx-noise-rate" text=${rate ? t('wrongRate', { rate: formatNumber(rate / 1000, { maximumFractionDigits: 1 }) }) : t('wrongRateUnknown')}></cd-note>`;
  }

  /**
   * Who sets the device's effects now, in one line: a game profile's preset
   * (`profile_preset`) until it stops applying or one of the device's settings
   * is changed here, else the device's own settings, said only while the
   * plugin runs them (not before it is on the device, nor while it passes the
   * sound through untouched). So a game profile's preset never looks like
   * settings that reset.
   * @param {any} fx @param {DeviceKind} kind @param {FxDevice} dev
   */
  #inCharge(fx, kind, dev) {
    if (!dev.profile && !pluginRuns(fx, dev.plugin)) return nothing;
    const name = dev.profile ? presetName(fx, kind, dev.profile) : '';
    return html`<p class=${`afx-in-charge${dev.profile ? ' profile' : ''}`} data-role="afx-profile" data-preset=${dev.profile ?? ''}
      title=${dev.profile ? t('profileText', { name }) : t('ownText')}><span class="afx-in-charge-text">${dev.profile ? t('profileOn', { name }) : t('own')}</span></p>`;
  }

  /** The effects' switch. @param {DeviceKind} kind @param {FxDevice} dev @param {boolean} off */
  #enabled(kind, dev, off) {
    return settingRow({
      id: 'afx-enabled', heading: t('enabled'), help: t('enabledText'),
      content: html`<cd-switch label=${t('enabled')} hide-label data-role="afx-enabled" .checked=${live(dev.enabled)} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => {
          const on = /** @type {any} */ (e.currentTarget).checked;
          this.change(kind, dev.id, 'afx-enabled', { enabled: on }, t(on ? 'on' : 'off', { name: dev.name }));
        }}></cd-switch>`,
    });
  }

  /** The preset, one of the kind's. @param {any} fx @param {DeviceKind} kind @param {FxDevice} dev @param {boolean} off */
  #preset(fx, kind, dev, off, withSaved = false) {
    const saved = withSaved ? savedOf(fx, kind, dev.id) : [];
    if (saved.length) {
      const options = [
        ...(dev.preset ? [] : [{ value: '', label: t('customOption') }]),
        ...presetsOf(fx, kind).map((p) => ({ value: p.id, label: p.name })),
        ...saved.map((p) => ({ value: `saved:${p.name}`, label: p.name, group: t('yours') })),
      ];
      return settingRow({
        id: 'afx-preset', heading: t('preset'), help: t('presetText'), stack: true,
        content: html`<cd-select small label=${t('preset')} hide-label data-role="afx-preset" ?disabled=${off}
          .options=${options} .value=${live(dev.preset ?? '')}
          @change=${(/** @type {Event} */ e) => {
            const v = String(/** @type {any} */ (e.currentTarget).value);
            const p = v.startsWith('saved:') ? saved.find((x) => `saved:${x.name}` === v) : null;
            if (p) {
              this.change(kind, dev.id, 'afx-saved', { settings: p.settings, ...(p.enabled === null ? turnOn(dev) : { enabled: p.enabled }) },
                t('savedUsed', { name: p.name }));
            } else if (v) {
              const on = turnOn(dev, v);
              this.change(kind, dev.id, 'afx-preset', { preset: v, ...on }, t(on.enabled ? 'presetOn' : 'presetSet', { name: presetName(fx, kind, v) }));
            }
          }}></cd-select>`,
      });
    }
    return settingRow({
      id: 'afx-preset', heading: t('preset'), help: t('presetText'), description: dev.preset ? '' : html`<span class="settings-muted">${t('custom')}</span>`,
      stack: true,
      content: html`<cd-segmented small label=${t('preset')} hide-label data-role="afx-preset" ?disabled=${off}
        .options=${presetsOf(fx, kind).map((p) => ({ value: p.id, label: p.name }))} .value=${live(dev.preset ?? '')}
        @change=${(/** @type {Event} */ e) => {
          const preset = /** @type {any} */ (e.currentTarget).value;
          const name = presetName(fx, kind, preset);
          const on = turnOn(dev, preset);
          this.change(kind, dev.id, 'afx-preset', { preset, ...on }, t(on.enabled ? 'presetOn' : 'presetSet', { name }));
        }}></cd-segmented>`,
    });
  }

  /**
   * A device's effects on its page: what the module brings, without it; else,
   * in Simple, the plugin in one line, the effects' switch, the preset (the
   * saved presets in its list, under Yours), the volume and (a microphone's) noise removal; in Advanced the status line, the
   * plugin with all its buttons, the switch, the preset, the saved presets, the
   * chain and the editor of the stage chosen (`stage`, its key; while none is,
   * an output's equaliser, a microphone's first one). Both views change the same settings: switching between
   * them changes nothing.
   * @param {DeviceKind} kind @param {string} id @param {string} name  Its name, while the effects don't list it.
   * @param {string} stage @param {(key: string) => void} pick  Chooses a stage.
   * @param {'simple' | 'advanced'} [mode]
   */
  pane(kind, id, name, stage, pick, mode = 'advanced') {
    const fx = this.fx;
    if (!fx) return html`<p class="settings-loading" role="status">${t('loading')}</p>`;
    if (fx.missing) return html`<div class="afx-window">${olderNote(t('older'))}</div>`;
    if (!isInstalled(fx)) return this.#module(kind);
    const dev = deviceOf(fx, kind, id);
    const status = html`<p class="settings-lines afx-status" data-role="afx-status">${this.error ? html`<span class="settings-warn">${this.error}</span>` : line(hostLine(fx))}</p>`;
    if (!dev) {
      const error = typeof fx.devices_error === 'string' ? fx.devices_error : '';
      const why = error ? `${error.charAt(0).toUpperCase()}${error.slice(1)}.` : t('notListed', { name });
      return html`<div class="afx-window">${status}<cd-note tone="warn" text=${why}></cd-note></div>`;
    }
    const off = !here();
    const gone = dev.connected ? nothing : html`<cd-note text=${t('gone')}></cd-note>`;
    if (mode === 'simple') {
      return html`<div class="afx-window" data-kind=${kind} data-mode="simple">
        ${this.#pluginLine(fx, kind, dev, off)}
        ${this.#inCharge(fx, kind, dev)}
        ${gone}
        <div class="afx-rows">
          ${this.#enabled(kind, dev, off)}
          ${this.#preset(fx, kind, dev, off, true)}
          ${this.#volume(fx, kind, dev, off)}
          ${kind === 'input' ? this.#noise(fx, dev, off) : nothing}
        </div>
      </div>`;
    }
    const stages = stagesOf(kind, dev.settings, fx);
    // An output opens on its equaliser, though the gain before it runs first.
    const chosen = stages.find((st) => st.key === stage) ?? (kind === 'output' ? stages.find((st) => st.key === 'eq') : null) ?? stages[0];
    return html`<div class="afx-window" data-kind=${kind} data-mode="advanced">
      ${status}
      ${this.#inCharge(fx, kind, dev)}
      ${gone}
      <div class="afx-rows">
        ${this.#pluginPart(fx, kind, dev, off)}
        ${this.#enabled(kind, dev, off)}
        ${this.#preset(fx, kind, dev, off)}
        ${this.#saved(kind, dev, off)}
      </div>
      ${this.#chain(kind, dev, stages, chosen, pick)}
      <div class="afx-editor" data-role="afx-editor" data-stage=${chosen.key}>${this.#stage(kind, dev, chosen, off)}</div>
    </div>`;
  }
}
