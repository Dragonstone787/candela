// @ts-check
// The Audio page's parts that come from the audio service's newer APIs
// (docs/develop/website.md, "The pages"), each in a named place of the page, and each
// showing nothing, and no control, until its API answers and says it can:
//
// - Game profiles: the header's button to their side panel
//   (`#/audio/profiles`) shows once `/api/audio/game-profiles` answers
//   (`profilesShown`); `profilesPanel` is its content (pages/audio/profiles.js).
// - Programs (pages/audio/programs.js, from `/api/audio/apps` and
//   `/api/audio/chatmix`): `chatmixSwitch` (ChatMix's switch and quieter
//   music's, in the section's head) and `chatmix` (their bars while they are
//   on), `programs` (a channel's
//   program: its tag chip, its game icon, and its "Plays on" and tag in the
//   row's ⋯ menu), `programRows` (the programs that play but aren't channels
//   of the stream mix, as rows after the channels) and `meOutput` (on "You
//   hear on": the headset it belongs to with its battery, and the game profile
//   that made it the default).
// - A device's settings: `hardwareCard` (the Candela device the sound device
//   belongs to, `linked`: a link to its page with its battery, and to its own
//   settings), `noiseStrength` (the noise removal's Off, Low, Medium, High in
//   Advanced; pages/audio/noise.js), `testCard` (a microphone's test
//   recording, in both views; pages/audio/test.js), `whoCard` (who hears the
//   microphone, in both views; pages/audio/who.js) and `measureCard` (Set up by
//   measuring, in Simple; pages/audio/measure.js).

import { html, nothing } from '../../base/lit.js';
import { icon } from '../../base/element.js';
import { messages } from '../../lib/i18n.js';
import { batteryText, linkedDevice, linkedHref } from '../../lib/audio-apps.js';
import { deviceOf, isInstalled } from '../../lib/micfx.js';
import '../../kit/button.js';
import { card } from '../settings/parts.js';
import { here } from '../settings/store.js';
import { AudioPrograms } from './programs.js';
import { AudioProfiles } from './profiles.js';
import { AudioNoise } from './noise.js';
import { AudioTest } from './test.js';
import { AudioWho } from './who.js';
import { AudioMeasure } from './measure.js';

/** @typedef {import('../../lib/micfx.js').DeviceKind} DeviceKind */
/** @typedef {import('../../lib/micfx.js').FxDevice} FxDevice */
/** @typedef {import('../../lib/micfx.js').MicFxStage} MicFxStage */
/** @typedef {import('../../lib/audio.js').ListedDevice} ListedDevice */

/** The words (lib/i18n.js), in one place. */
const t = messages('audio.extras', {
  partOf: 'Part of',
  linkedTitle: '{name} on the Devices page',
  battery: 'Battery {text}',
  hardwareHeadset: 'This sound device is {name}’s. Its own settings (such as sidetone, the microphone’s level, auto-off) are in its Headset tab on the Devices page.',
  hardwareMicrophone: 'This sound device is {name}’s. Its own settings are in its Microphone tab on the Devices page.',
  hardwareOther: 'This sound device is {name}’s. Its own settings are on its page under Devices.',
  openHeadset: 'Headset settings',
  openMicrophone: 'Microphone settings',
  openOther: 'Its page',
  openFull: '{name}’s settings on the Devices page',
});

/**
 * The parts of the Audio page that come from the service's newer APIs.
 */
export class AudioExtras {
  /**
   * @param {import('../../base/element.js').CdElement & { route: string[], devices: any,
   *   effects: import('./effects.js').AudioEffects }} host
   */
  constructor(host) {
    this.host = host;
    /** @type {AudioProfiles} */
    let profiles;
    /** The programs and ChatMix. */
    this.programs = new AudioPrograms(host, { profileName: () => profiles.profileName(), outputBy: () => profiles.outputBy() });
    /** The game profiles. */
    this.gameProfiles = profiles = new AudioProfiles(host, this.programs);
    /** A microphone's noise removal's strength. */
    this.noise = new AudioNoise(host);
    /** A microphone's test recording. */
    this.test = new AudioTest(host);
    /** Who hears a microphone. */
    this.who = new AudioWho(host);
    /** A microphone's Set up by measuring. */
    this.measure = new AudioMeasure(host);
  }

  /** Asks again now (the page opened). */
  now() {
    this.programs.now();
    this.gameProfiles.now();
  }

  /** Whether the header has Game profiles. */
  profilesShown() {
    return this.gameProfiles.view() !== null;
  }

  /** Whether the Game profiles are still being asked for the first time (from this PC). */
  profilesPending() {
    return !this.gameProfiles.answered && here();
  }

  /** The game profiles, in their side panel. */
  profilesPanel() {
    return this.gameProfiles.render();
  }

  /** ChatMix's switch and quieter music's, in the Programs head. */
  chatmixSwitch() {
    return html`${this.programs.chatmixSwitch()}${this.programs.quietSwitch()}`;
  }

  /** Their bars under the Programs head, each while it is on. */
  chatmix() {
    return html`${this.programs.chatmixBar()}${this.programs.quietBar()}`;
  }

  /** On "You hear on": the headset the output belongs to, and the game profile that set it. */
  meOutput() {
    return this.programs.meOutput();
  }

  /**
   * The programs that play but aren't channels, as rows after the channels.
   * @param {string[]} channels  The channels' program files.
   * @param {((p: { exe: string, name: string }) => void) | null} add  Makes one a channel; null where the stream mix can't.
   */
  programRows(channels, add) {
    return this.programs.rows(channels, add);
  }

  /**
   * In a device's settings, the Candela device the sound device belongs to: a
   * card with a link to its page and its battery, and to its own settings
   * (its Headset or Microphone tab), which aren't repeated here.
   * @param {ListedDevice} dev
   */
  hardwareCard(dev) {
    const l = linkedDevice(this.host.devices, dev.kind, dev.id);
    if (!l) return nothing;
    const bat = batteryText(l.battery);
    const help = l.kind === 'headset' ? t('hardwareHeadset', { name: l.name }) : l.kind === 'microphone' ? t('hardwareMicrophone', { name: l.name }) : t('hardwareOther', { name: l.name });
    return card(l.name, html`<div class="audio-hardware" data-role="audio-hardware">
      <p class="audio-linked" data-role="audio-linked">
        ${icon(l.kind === 'headset' ? 'k-headset' : dev.kind === 'output' ? 'volume' : 'mic', 'audio-device-icon')}
        <span>${t('partOf')} <a href=${linkedHref(l)} title=${t('linkedTitle', { name: l.name })} data-role="audio-linked-link">${l.name}</a></span>
        ${bat ? html`<span class="audio-chip" data-role="audio-linked-battery">${t('battery', { text: bat })}</span>` : nothing}
      </p>
      <cd-button small label=${`${l.kind === 'headset' ? t('openHeadset') : l.kind === 'microphone' ? t('openMicrophone') : t('openOther')} ›`}
        full-label=${t('openFull', { name: l.name })} href=${linkedHref(l, true)} data-role="audio-hardware-open"></cd-button>
    </div>`, { level: 3, id: 'set-audio-hardware', help });
  }

  /** The noise removal's strength, in its editor's row; nothing where the service has none. @param {FxDevice} dev @param {MicFxStage} st */
  noiseStrength(dev, st) {
    return this.noise.strength(dev, st);
  }

  /**
   * A microphone's test recording, a card of its own; nothing for an output,
   * without the module, or where the service can't record.
   * @param {ListedDevice} dev
   */
  testCard(dev) {
    if (dev.kind !== 'input' || !isInstalled(this.host.effects.fx)) return nothing;
    const fxDev = deviceOf(this.host.effects.fx, 'input', dev.id);
    return fxDev ? this.test.card(fxDev) : nothing;
  }

  /**
   * Who hears a microphone, a card of its own; nothing for an output or
   * without the module.
   * @param {ListedDevice} dev
   */
  whoCard(dev) {
    if (dev.kind !== 'input' || !isInstalled(this.host.effects.fx)) return nothing;
    const fxDev = deviceOf(this.host.effects.fx, 'input', dev.id);
    return fxDev ? this.who.card(fxDev) : nothing;
  }

  /**
   * A microphone's Set up by measuring, in Simple; nothing in Advanced, for an
   * output, without the module, or where the service can't measure.
   * @param {ListedDevice} dev @param {'simple' | 'advanced'} mode
   */
  measureCard(dev, mode) {
    if (mode !== 'simple' || dev.kind !== 'input' || !isInstalled(this.host.effects.fx)) return nothing;
    const fxDev = deviceOf(this.host.effects.fx, 'input', dev.id);
    return fxDev ? this.measure.card(fxDev) : nothing;
  }
}
