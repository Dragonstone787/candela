// @ts-check
// "Who hears this" in a microphone's settings on the Audio page
// (`GET /api/micfx/listeners`, docs/develop/api/microphone-tests.md), in Simple and in Advanced: the
// programs recording from the microphone now (their icon and name as the
// overview shows them), each through Candela's effects or around them; with the
// effects on, the programs recording from another input instead (which one, and
// what to do: choose this microphone there, or add the plugin to that input);
// and, for a chat program that gets the effects, one line that its own voice
// processing can go off (dismissed for good in this browser). A microphone muted
// in Windows says so first: then nobody hears it (with Hold to talk: only while
// its key is down).
//
// The list has a fixed height, so nothing under it moves as programs start
// and stop recording; it says so when none does, in the same place. Asked for
// every two seconds while a microphone's page shows, on this PC, with the
// Audio effects module.

import { html, nothing } from '../../base/lit.js';
import { api } from '../../lib/api.js';
import { audioView } from '../../lib/audio.js';
import { messages } from '../../lib/i18n.js';
import { chatHint, chatHints, elsewhereWords, emptyWords, listenersOf, throughWords } from '../../lib/who-hears.js';
import { storage } from '../../core.js';
import { poll } from '../../ui.js';
import '../../kit/button.js';
import { card } from '../settings/parts.js';
import { here } from '../settings/store.js';
import { avatar } from './strip.js';

/** @typedef {import('../../lib/micfx.js').FxDevice} FxDevice */
/** @typedef {import('../../lib/who-hears.js').Listeners} Listeners */
/** @typedef {import('../../base/lit.js').ReactiveController} ReactiveController */

/** The words of the card, in one place for translations; the programs' are lib/who-hears.js's. */
const t = messages('audio.who', {
  title: 'Who hears this',
  help: 'The programs recording from this microphone now, and whether they get Candela’s effects; with the effects on, also the programs recording from another input instead. Read from Windows every few seconds.',
  reading: 'Looking for programs that record…',
  others: 'Recording from another input',
  gotIt: 'Got it',
  gotItFull: 'Hide this hint for {name}',
  muted: 'Muted in Windows: no program hears this microphone until it is unmuted.',
  held: 'Hold to talk: programs hear this microphone only while you hold the key.',
});

/** Where the chat hints dismissed in this browser are kept (program files). */
const DISMISSED = 'audio.chat-hint-dismissed';

/**
 * A microphone's "Who hears this": asks the service while its page shows and
 * renders the card.
 * @implements {ReactiveController}
 */
export class AudioWho {
  /** @param {import('../../base/element.js').CdElement & { route?: string[] }} host */
  constructor(host) {
    this.host = host;
    host.addController(this);
    /** The microphone whose page shows ('' for none). */
    this.mic = '';
    /** The last answer, for `this.mic`. @type {Listeners | null} */
    this.now = null;
    /** Not asked again before this (ms); Infinity with a service without it. */
    this.nextAt = 0;
    /** @type {string[]} */
    this.dismissed = (() => {
      const v = storage.get(DISMISSED, []);
      return Array.isArray(v) ? v.filter((x) => typeof x === 'string') : [];
    })();
  }

  hostConnected() {
    this.nextAt = 0;
    poll(() => this.#ask(), 500, this.host.life);
  }

  async #ask() {
    const mic = this.mic;
    if (!mic || !audioView(this.host.route ?? []).device || Date.now() < this.nextAt || !here()) return;
    this.nextAt = Date.now() + 2000;
    let v;
    try {
      v = await api.get(`/api/micfx/listeners?microphone=${encodeURIComponent(mic)}`);
    } catch (e) {
      if (/** @type {any} */ (e).missing) this.nextAt = Infinity;
      return;
    }
    const l = listenersOf(v);
    if (!this.host.isConnected || !l || l.microphone !== this.mic) return;
    this.now = l;
    this.host.requestUpdate();
  }

  /** @param {string} exe */
  #dismiss(exe) {
    this.dismissed = [...this.dismissed, exe.toLowerCase()];
    storage.set(DISMISSED, this.dismissed);
    this.host.requestUpdate();
  }

  /**
   * The card on a microphone's page; nothing from another computer, for a
   * microphone that isn't connected, or with a service without it.
   * @param {FxDevice} dev
   */
  card(dev) {
    if (this.mic !== dev.id) {
      this.mic = dev.id;
      this.now = null;
      if (this.nextAt !== Infinity) this.nextAt = 0;
      queueMicrotask(() => this.#ask());
    }
    if (!here() || !dev.connected || this.nextAt === Infinity) return nothing;
    const l = this.now;
    const rows = [];
    if (!l) rows.push(html`<li class="wh-empty settings-muted" data-role="afx-who-empty">${t('reading')}</li>`);
    else {
      for (const p of l.programs) {
        const how = throughWords(p.through);
        rows.push(html`<li class="wh-row" data-exe=${p.exe} data-through=${p.through} data-role="afx-who-program">
          ${avatar({ kind: 'app', name: p.name, src: p.icon })}
          <span class="wh-text"><b class="wh-name">${p.name}</b><small class="settings-muted" title=${how.text}>${how.text}</small></span>
          <span class=${`audio-chip wh-chip${how.tone ? ` ${how.tone}` : ''}`}>${how.label}</span>
        </li>`);
      }
      if (l.elsewhere.length) rows.push(html`<li class="wh-sep settings-muted">${t('others')}</li>`);
      for (const e of l.elsewhere) {
        const w = elsewhereWords(e, dev.name, l.wavelink.records);
        rows.push(html`<li class="wh-row wh-other" data-exe=${e.exe} data-plugin=${e.plugin} data-role="afx-who-elsewhere">
          ${avatar({ kind: 'app', name: e.name, src: e.icon })}
          <span class="wh-text"><b class="wh-name">${e.name} <span class="settings-muted">${w.label}</span></b><small class="settings-muted" title=${w.text}>${w.text}</small></span>
          <span class=${`audio-chip wh-chip${w.tone ? ` ${w.tone}` : ''}`}>${w.chip}</span>
        </li>`);
      }
      if (!l.programs.length && !l.elsewhere.length) rows.push(html`<li class="wh-empty settings-muted" data-role="afx-who-empty">${emptyWords(l)}</li>`);
      for (const p of chatHints(l, this.dismissed)) {
        rows.push(html`<li class="wh-hint" data-exe=${p.exe} data-role="afx-who-hint">
          <small>${chatHint(p.name)}</small>
          <cd-button small ghost label=${t('gotIt')} full-label=${t('gotItFull', { name: p.name })} data-role="afx-who-hint-hide" @click=${() => this.#dismiss(p.exe)}></cd-button>
        </li>`);
      }
    }
    const body = html`<div class="wh" data-role="afx-who" data-mic=${dev.id}>
      ${dev.held ? html`<p class="settings-muted wh-muted" data-role="afx-who-held">${t('held')}</p>`
        : dev.muted === true ? html`<p class="settings-warn wh-muted" data-role="afx-who-muted">${t('muted')}</p>` : nothing}
      <ul class="wh-list" role="list" aria-live="polite">${rows}</ul>
    </div>`;
    return card(t('title'), body, { level: 3, id: 'set-afx-who', help: t('help') });
  }
}
