// @ts-check
// The parts of a row on the Audio page's overview (docs/develop/website.md, "The pages"), shared
// by the stream mix's channels (pages/audio/mixes.js) and the programs only you hear
// (pages/audio/programs.js):
//
// - `avatar`: the program's own icon where the service has one
//   (`/api/audio/apps`), else the game's icon where Candela found one for it
//   (`/api/games/catalog`), else the program's initials (also when the icon
//   doesn't load); a device's glyph.
// - `fader`: a fader lying down in its column, Me's or Stream's colour: its
//   mute, the slider and its number in percent, always shown, in tabular
//   figures so the numbers line up down the page (still typed into).
// - `noFader`: the place of a fader a row doesn't have, saying why.
// - `moreMenu`: the ⋯ that holds the rest (Plays on, the tag, Remove).
// - `tagChip`: a program's Game, Chat or Music tag.

import { html, keyed, nothing } from '../../base/lit.js';
import { icon } from '../../base/element.js';
import { initials } from '../../lib/game-library.js';
import { messages } from '../../lib/i18n.js';
import { tagName } from '../../lib/audio-apps.js';
import '../../kit/button.js';
import { menuItems } from '../../kit/menu.js';
import '../../kit/slider.js';

/** @typedef {import('../../lib/mixes.js').Fader} Fader */

/** The words (lib/i18n.js), in one place. */
const t = messages('audio.strip', {
  mute: 'Mute',
  more: 'More for {name}',
});

/** An icon that didn't load hides, and the initials after it show. @param {Event} e */
const broken = (e) => { /** @type {HTMLImageElement} */ (e.currentTarget).hidden = true; };

/**
 * A row's picture: the program's or the game's icon, a device's glyph, or the
 * initials.
 * @param {{ kind: 'app' | 'output' | 'input', name: string, src?: string }} o
 */
export function avatar({ kind, name, src = '' }) {
  if (kind !== 'app') return html`<span class="mx-avatar glyph" aria-hidden="true">${icon(kind === 'output' ? 'volume' : 'mic')}</span>`;
  // Keyed by its address, so a new icon gets a fresh <img> (not one hidden by an old failure).
  if (src) {
    return html`<span class="mx-avatar img" aria-hidden="true">${keyed(src, html`<img src=${src} alt="" decoding="async" loading="lazy" draggable="false" @error=${broken}>`)}<span class="mx-avatar-letters">${initials(name)}</span></span>`;
  }
  return html`<span class="mx-avatar letters" aria-hidden="true">${initials(name)}</span>`;
}

/**
 * A fader lying down with its mute and its number. Its level is bound plainly,
 * not with live(): the page renders again with every answer, and live() would
 * put a fader being dragged back where it was each time.
 * @param {{ which: 'monitor' | 'stream' | 'volume', label: string, muteLabel: string, f: Fader, off: boolean,
 *   role: string, muteRole: string, onLevel: (level: number) => void, onMute: () => void }} o
 */
export function fader({ which, label, muteLabel, f, off, role, muteRole, onLevel, onMute }) {
  const tone = which === 'stream' ? 'stream' : 'me';
  return html`<div class=${`au-fader ${tone}${f.muted ? ' muted' : ''}`} data-fader=${which}>
    <cd-button class="au-mute" small ghost icon-only icon=${f.muted ? 'mute' : 'volume'} label=${t('mute')} full-label=${muteLabel}
      pressed=${f.muted ? 'true' : 'false'} ?disabled=${off} data-role=${muteRole} @click=${onMute}></cd-button>
    <cd-slider class="au-slider" label=${label} hide-label percent .value=${f.level} min="0" max="1" step="0.01" ?disabled=${off}
      data-role=${role} @change=${(/** @type {Event} */ e) => onLevel(Number(/** @type {any} */ (e.currentTarget).value))}></cd-slider>
  </div>`;
}

/**
 * The place of a fader the row doesn't have: why, in words.
 * @param {'monitor' | 'stream'} which @param {string} why
 */
export function noFader(which, why) {
  return html`<span class="au-none" data-fader=${which} title=${why}>${why}</span>`;
}

/**
 * The ⋯ menu of a row, from the row's actions (which its right click shows
 * too, `actions(spec)` on the row); nothing without items.
 * @param {import('../../kit/menu.js').Actions} spec @param {string} role @param {boolean} [off]
 */
export function moreMenu(spec, role, off = false) {
  const items = menuItems(spec);
  const name = String(spec.name);
  if (!items.length) return nothing;
  return html`<cd-menu class="mx-menu" placement="bottom-end" label=${t('more', { name })} .items=${items}>
    <cd-button small ghost icon-only icon="more" label=${t('more', { name })} ?disabled=${off} data-role=${role}></cd-button>
  </cd-menu>`;
}

/** A program's tag, as a chip; nothing without one. @param {string} tag @param {string} [state]  What ChatMix does to it now. */
export function tagChip(tag, state = '') {
  const name = tagName(tag);
  return name ? html`<span class=${`mx-tag ${tag}`} title=${state || nothing} data-role="mx-tag">${name}</span>` : nothing;
}
