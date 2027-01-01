// @ts-check
// The Now block (docs/develop/website-frame.md, "The frame"): the profile running, quick
// lighting over it, the master brightness and the lights on or off, the monitors'
// own brightness (shell/monitors.js), and the connection to the service. At the foot of the side nav, above Settings; in
// the rail, a popover from its button; on a phone, in the More sheet. Every
// <cd-now> shows the same state (`now`, shell/now-state.js).
// This module loads once the first page shows (shell/app.js), so the kit's
// controls the block is made of are not part of the start.
//
// Quick lighting: a row of looks (the profile's own lighting first, then a few
// effects as small thumbnails) and a row of colours, the accent colour first.
// Picking one covers the profile's lighting on every device for a while; nothing
// of the profile changes (shell/quick-lighting.js). While one covers, the block
// says which, with "Back to <profile>" and "Add to effects".

import { CdElement, icon } from '../base/element.js';
import { html, live as liveValue, nothing } from '../base/lit.js';
import { autoReason, autoShort, autoUntil } from '../lib/schedule.js';
import { shownEffect } from '../lib/accent.js';
import { inSentence } from '../lib/i18n.js';
import { ACCENT, colourBody, colourOf, DEFAULT_COLOUR, followAccent, colourLabel, lookBody, lookOf, offeredLooks, ONE_COLOURS } from '../lib/quick-lighting.js';
import { loadEffects, store } from '../core.js';
import { activateProfile } from '../shell.js';
import { effectThumb } from '../editors/effects.js';
import { ledAccent } from '../theme/appearance.js';
import '../kit/select.js';
import '../kit/slider.js';
import '../kit/switch.js';
import { now, patch, setBrightness, toggleLights } from './now-state.js';
import { endQuick, keepQuick, pickQuick } from './quick-lighting.js';
import './monitors.js';
import { t } from './words.js';

/** The connection, in words. @param {string} state */
const connText = (state) => t(/** @type {any} */ (`conn.${['live', 'connecting', 'offline', 'paused'].includes(state) ? state : 'connecting'}`));
/** @param {string} state */
const connTitle = (state) => t(/** @type {any} */ (`conn.${['live', 'connecting', 'offline', 'paused'].includes(state) ? state : 'connecting'}Title`));

/** The colours in the block after the accent: six of One colour's (Yellow and Cyan are left out for the room), then any other. */
const COLOURS = ONE_COLOURS.filter((hex) => hex !== '#ffd000' && hex !== '#00d8ff');

/** The colour Breathing takes: the last one picked, or ACCENT (every block shares it). */
let colour = DEFAULT_COLOUR;
/** A colour as a hex: the accent as it is now. @param {string} c */
const hexOf = (c) => (c === ACCENT ? ledAccent.value || DEFAULT_COLOUR : c);

/** A <cd-now>'s thumbnails, by look id. @typedef {Map<string, ReturnType<typeof effectThumb>>} Thumbs */

/** A Now block. */
export class CdNow extends CdElement {
  /** @type {Thumbs} */
  #thumbs = new Map();

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'now';
    // The effects' examples, so a look sends what its thumbnail shows.
    if (!store.effects) loadEffects().then(() => this.requestUpdate(), () => {});
  }

  /** What a look sends: Breathing in the colour picked last. @param {import('../lib/quick-lighting.js').QuickLook} look */
  #body(look) {
    const body = lookBody(look, hexOf(colour), store.effects?.effects);
    return look.coloured && colour === ACCENT ? followAccent(body, t('quick.accentLook', { look: look.name })) : body;
  }

  /** The thumbnail of a look (`body`: what it sends). @param {import('../lib/quick-lighting.js').QuickLook} look @param {import('../lib/quick-lighting.js').QuickBody} body */
  #thumb(look, body) {
    const effect = shownEffect(body, ledAccent.value);
    let th = this.#thumbs.get(look.id);
    if (!th) {
      th = effectThumb(effect, { w: 36, h: 24 });
      th.canvas.classList.add('shell-quick-thumb');
      // The button sizes it (css/shell.css); fit() draws it for that size once shown.
      th.canvas.style.removeProperty('width');
      th.canvas.style.removeProperty('height');
      this.#thumbs.set(look.id, th);
    } else if (JSON.stringify(th.effect) !== JSON.stringify(effect)) {
      th.set(effect);
    }
    return th;
  }

  /** Breathing, while it shows. */
  #breathing() {
    const breathing = offeredLooks(store.effects?.effects).find((l) => l.coloured);
    return breathing && lookOf(now.value.quick) === breathing.id ? breathing : null;
  }

  /** A colour picked (a hex, or ACCENT): Breathing takes it while it shows, anything else turns into the colour. @param {string} c */
  #pickColour(c) {
    colour = c;
    const breathing = this.#breathing();
    const one = colourBody(hexOf(c));
    pickQuick(breathing ? this.#body(breathing) : c === ACCENT ? followAccent(one, t('quick.accent')) : one);
  }

  /** What picking a colour does, in words. @param {string} name */
  #colourTitle(name) {
    const breathing = this.#breathing();
    const colourName = inSentence(name);
    return breathing ? t('quick.breatheIn', { look: breathing.name, colour: colourName }) : t('quick.allIn', { colour: colourName });
  }

  /** The accent as a swatch, once the service said what it is. @param {string | null} current */
  #accentSwatch(current) {
    const accent = ledAccent.value;
    if (!accent) return nothing;
    const breathing = this.#breathing();
    return html`<button type="button" class="shell-quick-swatch shell-quick-accent" data-colour=${accent}
      aria-pressed=${String(current === `colour:${ACCENT}`)} aria-label=${t('quick.accent')}
      title=${breathing ? t('quick.accentLook', { look: breathing.name }) : t('quick.accentAll')}
      @click=${() => this.#pickColour(ACCENT)}><i></i></button>`;
  }

  #quick() {
    const { quick, active } = now.value;
    const looks = offeredLooks(store.effects?.effects);
    const current = lookOf(quick);
    const own = colourOf(quick);
    if (own) colour = own;
    const ownColour = current?.startsWith('colour:') && ![ACCENT, ...COLOURS].includes(current.slice(7));
    const profile = active || t('quick.theProfile');
    return html`<div class="shell-quick" role="group" aria-label=${t('quick.title')} data-part="quick" ?data-on=${!!quick}>
      ${quick
        ? html`<p class="shell-quick-on" role="status" data-role="quick-state"><span class="shell-quick-on-text">${t('quick.on')} <b>${quick.name}</b></span></p>`
        : html`<p class="shell-quick-title" aria-hidden="true">${t('quick.title')}</p>`}
      <div class="shell-quick-looks">
        <button type="button" class="shell-quick-look shell-quick-own-look" data-look="profile" aria-pressed=${String(!quick)}
          aria-label=${t('quick.profileLook', { profile })} title=${quick ? t('quick.back', { profile }) : t('quick.profileShows', { profile })}
          @click=${() => endQuick()}>${icon('profiles')}</button>
        ${looks.map((l) => {
          const body = this.#body(l);
          const th = this.#thumb(l, body);
          return html`<button type="button" class="shell-quick-look" data-look=${l.id} aria-pressed=${String(current === l.id)}
            aria-label=${body.name} title=${body.name}
            @pointerenter=${() => th.play()} @pointerleave=${() => th.stop()}
            @click=${() => pickQuick(body)}>${th.canvas}</button>`;
        })}
      </div>
      <div class="shell-quick-colours">
        ${this.#accentSwatch(current)}
        ${COLOURS.map((hex) => html`<button type="button" class="shell-quick-swatch" data-colour=${hex}
          aria-pressed=${String(current === `colour:${hex}`)} aria-label=${colourLabel(hex)} title=${this.#colourTitle(colourLabel(hex))}
          @click=${() => this.#pickColour(hex)}><i></i></button>`)}
        <label class="shell-quick-swatch shell-quick-pick" title=${t('quick.another')} ?data-pressed=${ownColour}>
          <span class="vh">${t('quick.another')}</span>
          <input type="color" .value=${liveValue(hexOf(colour))} @change=${(/** @type {Event} */ e) => this.#pickColour(/** @type {HTMLInputElement} */ (e.target).value)}>
          ${icon('plus')}</label>
      </div>
      ${quick ? html`<div class="shell-quick-acts">
        <button type="button" class="shell-quick-act" data-role="quick-back" @click=${() => endQuick()}><span>${t('quick.back', { profile })}</span></button>
        <button type="button" class="shell-quick-act" data-role="quick-keep" title=${t('quick.keepTitle', { profile })}
          @click=${() => keepQuick()}><span>${t('quick.keep')}</span></button>
      </div>` : nothing}
    </div>`;
  }

  render() {
    const { profiles, active, selected, auto, brightness, here, conn } = now.value;
    const lightsOn = brightness > 0.001;
    const onlyHere = here ? nothing : t('now.onlyHere');
    const autoTitle = auto ? `${t('now.autoTitle', { profile: auto.profile, reason: autoReason(auto) })}${selected && selected !== auto.profile
      ? ` ${t('now.autoBack', { selected, until: autoUntil(auto) })}` : ''}` : '';
    return html`<section class="shell-now" aria-label=${t('now.title')}>
      <div class="shell-now-profile" title=${t('now.profile')}>
        ${icon('profiles', 'shell-now-icon')}
        <cd-select label=${t('now.profile')} hide-label small .options=${profiles.length ? profiles : [{ value: '', label: t('now.noProfiles') }]}
          .value=${liveValue(active)} ?disabled=${!profiles.length}
          @change=${(/** @type {Event} */ e) => {
            const v = String(/** @type {any} */ (e.currentTarget).value);
            if (v && v !== now.value.active) activateProfile(v).finally(() => patch({}));
          }}></cd-select>
      </div>
      ${auto ? html`<p class="shell-now-auto" title=${autoTitle}>${icon('bolt')}<span>${t('now.auto', { why: autoShort(auto) })}</span></p>` : nothing}
      ${this.#quick()}
      <div class="shell-now-bright" title=${onlyHere}>
        <span class="shell-now-lights" title=${here ? (lightsOn ? t('now.lightsOff') : t('now.lightsOn')) : onlyHere}>
          <cd-switch label=${t('now.lights')} hide-label .checked=${liveValue(lightsOn)} ?disabled=${!here}
            @change=${() => toggleLights()}></cd-switch></span>
        <cd-slider label=${t('now.brightness')} hide-label percent .value=${liveValue(brightness)} ?disabled=${!here}
          @input=${(/** @type {Event} */ e) => setBrightness(Number(/** @type {any} */ (e.currentTarget).value))}></cd-slider>
      </div>
      <cd-monitors></cd-monitors>
      <a class="shell-now-conn" href="#/settings/general/about-version" data-state=${conn} title=${connTitle(conn)}><span class="shell-now-dot" aria-hidden="true"></span><span>${connText(conn)}${conn === 'live'
        ? ` · ${here ? t('conn.thisPc') : t('conn.otherPc')}` : ''}</span></a>
    </section>`;
  }

  updated() {
    // The swatches' colours (the page's security policy refuses style attributes).
    for (const sw of this.querySelectorAll('.shell-quick-swatch[data-colour] > i')) {
      /** @type {HTMLElement} */ (sw).style.setProperty('--sw', /** @type {HTMLElement} */ (sw.parentElement).dataset.colour || '');
    }
    for (const th of this.#thumbs.values()) if (th.canvas.isConnected) th.fit();
  }
}
customElements.define('cd-now', CdNow);
