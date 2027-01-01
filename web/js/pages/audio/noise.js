// @ts-check
// A microphone's noise removal in its settings on the Audio page
// (`/api/micfx`, docs/develop/api/audio-effects.md's micfx section): in Advanced, in the noise
// removal's editor, its strength: Off, Low, Medium or High (`noise_strength`,
// and any a newer service adds), and Custom, which only shows, when its
// reduction is none of theirs (the model and the exact reduction wait under
// Advanced, effects.js). How it stands (`plugin.noise_health`) is a line that
// is always in its place, in Simple and Advanced (effects.js); the test
// recording is a card of its own (test.js).

import { html, live, nothing } from '../../base/lit.js';
import { rawMicrophone, strengthsOf } from '../../lib/audio-apps.js';
import { messages } from '../../lib/i18n.js';
import '../../kit/segmented.js';
import { here } from '../settings/store.js';

/** @typedef {import('../../lib/micfx.js').DeviceKind} DeviceKind */
/** @typedef {import('../../lib/micfx.js').FxDevice} FxDevice */
/** @typedef {import('../../lib/micfx.js').MicFxStage} MicFxStage */

/** The words of the strength, in one place for translations. */
const t = messages('audio.noise', {
  strength: 'Strength',
  strengthText: 'Low leaves a little of the room, High may make a voice sound processed. All three cost the same. Lighter on the CPU: Light (RNNoise) in Advanced.',
  custom: 'Custom',
  customText: 'Your own reduction: none of the four strengths.',
  strengthSet: 'Noise removal: {name}',
});

/** A microphone's noise removal's strength, in its editor. */
export class AudioNoise {
  /** @param {{ effects: import('./effects.js').AudioEffects }} host */
  constructor(host) {
    this.host = host;
  }

  /* ─── On a microphone's page ─── */

  /**
   * The noise removal's strength, under its editor.
   * @param {FxDevice} dev @param {MicFxStage} st
   */
  strength(dev, st) {
    const fx = this.host.effects.fx;
    const strengths = strengthsOf(fx);
    const raw = rawMicrophone(fx, dev.id);
    const now = typeof raw?.noise_strength === 'string' ? raw.noise_strength : '';
    if (!strengths.length || !now) return nothing;
    /** @type {{ value: string, label: string, disabled?: boolean }[]} */
    const options = strengths.map((s) => ({ value: s.id, label: s.name }));
    if (now === 'custom') options.push({ value: 'custom', label: t('custom'), disabled: true });
    return html`<div class="nz-strength" data-role="afx-noise-strength-row">
      <cd-segmented small label=${t('strength')} hide-label title=${t('strengthText')} data-role="afx-noise-strength" .options=${options} .value=${live(now)} ?disabled=${!here()}
        @change=${(/** @type {Event} */ e) => {
          const next = String(/** @type {any} */ (e.currentTarget).value);
          if (next === 'custom') return;
          const name = strengths.find((s) => s.id === next)?.name ?? next;
          this.host.effects.change('input', dev.id, st.id, { noise_strength: next }, t('strengthSet', { name }));
        }}></cd-segmented>
      ${now === 'custom' ? html`<small class="settings-muted">${t('customText')}</small>` : nothing}
    </div>`;
  }
}
