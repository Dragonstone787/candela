// @ts-check
// The Audio page's stream mix (`/api/mixes`, candela-daemon/src/mixes.rs):
// channels of sound (a program, everything an output plays, or another
// input), each with a Me fader (how loud you hear it) and a Stream fader, and
// the stream mix of them that Candela's audio plugin adds to a real
// microphone after its effects, so every app recording it (OBS, Discord, a
// browser) gets voice and mix. No driver.
//
// Its parts stand in the overview's rows (pages/audio.js, ui-plan 8.12), in
// the columns the page shares, their explanations behind "?":
//
// - Add channel, in the Programs head: a window with the programs that have
//   sound open, the outputs and the inputs, each with why it can't be added
//   when it can't; a program only you hear also has "Add to stream" in its row.
// - Each channel, a row of Programs: its picture, name and what it is (or why
//   it stands as it does), its level, Me (an output's or an input's says why
//   it has none) and Stream with their mutes and numbers, its tag's chip and
//   its state's when it isn't simply in the mix; Plays on, the tag and Remove
//   in its ⋯ menu.
// - Stream, one row: how the stream mix stands (a Demo chip in the demo), the
//   mix's level, the microphone it goes out of (into a cable: whose voice goes
//   in) and, once a virtual cable such as VB-CABLE is found, through what;
//   under it Windows too old for one program's sound, or the line to install a
//   cable. Without the Audio effects module there is no row: the page's banner
//   says so once, with "?" and Install.
//
// Asked every two seconds while the page shows, the levels ten times a second
// (they only repaint the meters). Changes from this PC only; a fader counts
// once it is let go. What it says is lib/mixes.js's.

import { html, nothing, repeat } from '../../base/lit.js';
import { icon, setAttr } from '../../base/element.js';
import { api } from '../../lib/api.js';
import { isObj } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import {
  MIX_KEY, addBody, addables, cableName, cableOf, captureProblem, channelKey, channelsOf, microphoneChoices, microphoneOf, mixLevelOf, mixesInstalled,
  outputBody, outputChoice, outputChoices, outputOf, streamLine,
} from '../../lib/mixes.js';
import { poll } from '../../ui.js';
import { toast } from '../../kit/toast.js';
import '../../kit/button.js';
import '../../kit/dialog.js';
import '../../kit/select.js';
import '../../kit/help.js';
import { avatar, fader, moreMenu, noFader } from './strip.js';
import { actions } from '../../kit/menu.js';
import { here } from '../settings/store.js';

/** @typedef {import('../../lib/mixes.js').MixChannel} MixChannel */
/** @typedef {import('../../lib/mixes.js').Addable} Addable */
/** @typedef {import('../../lib/mixes.js').Fader} Fader */
/** @typedef {import('../../lib/mixes.js').MixLine} MixLine */
/** @typedef {import('../../base/lit.js').ReactiveController} ReactiveController */

/** How often the levels are asked for while the page shows (ms). */
const LEVELS_EVERY = 100;

/** The words (lib/i18n.js), in one place. */
const t = messages('audio.mixes', {
  mix: 'Stream mix',
  mixText: 'Your voice and the channels at their stream levels, mixed into the microphone after its effects: every app that records it (OBS, Discord, a browser) gets both. No driver and no virtual device.',
  routeAbout: 'About the stream mix',
  demoChip: 'Demo',
  demo: 'Demo: the programs, their sound and the plugin are only pretended here.',
  microphone: 'Stream mix goes out of',
  micKey: 'Goes out of',
  microphoneText: 'The microphone the stream mix is added to. Candela’s audio plugin must be on it (its settings, under Your voice or Other devices).',
  through: 'Through',
  output: 'Goes out through',
  outputText: 'Added to the microphone by Candela’s audio plugin, or played into a virtual cable that apps record as a microphone of its own.',
  voiceMic: 'Your voice',
  voiceMicText: 'The microphone whose voice, after its effects, goes into the cable with the channels.',
  cableMixText: 'Your voice (after its effects) and the channels at their stream levels, played into {cable}: choose {out} as the microphone in OBS, Discord or any other app. Your microphone itself stays as it is.',
  cableHint: 'A virtual cable makes the stream mix a microphone of its own: install VB-CABLE',
  cableHintLink: 'Modules › Virtual cable',
  goesInto: 'The stream mix goes into {name}',
  goesOutMic: 'The stream mix goes out of the microphone',
  goesOut: 'The stream mix goes out of {name}',
  goesOutNone: 'The stream mix goes out of no microphone',
  channelsText: 'Me: how loud you hear a program; at 0 % it is near silent (−60 dB), not muted, so its sound still reaches the stream mix. Stream: how loud a channel is in the stream mix.',
  add: 'Add channel',
  addTitle: 'Add a channel',
  addText: 'Only the programs you add are captured, and Candela never captures itself. A program that records the microphone can’t be added: it would hear itself back.',
  addButton: 'Add',
  addOne: 'Add {name}',
  programs: 'Programs',
  noPrograms: 'No program has sound open now. Start one, and it shows here.',
  outputs: 'Outputs',
  outputsText: 'Everything the output plays.',
  inputs: 'Other inputs',
  inputsText: 'Another microphone or line-in.',
  none: 'None listed.',
  playing: 'Playing',
  noMonitorOutput: 'Heard as the output plays it',
  noMonitorInput: 'Not played back',
  remove: 'Remove',
  streamOf: '{name}: stream level',
  monitorOf: '{name}: how loud you hear it',
  muteStream: 'Mute {name} in the stream mix',
  muteMonitor: 'Mute {name} for you',
  levelOf: '{name} level',
  added: '{name} is a channel now',
  removed: '{name} is no longer a channel',
  couldnt: 'Couldn’t {what}: {why}',
  couldntAsk: 'Couldn’t ask about the mixes: {why}',
  'what.microphone': 'choose the microphone',
  'what.output': 'choose where the stream mix goes',
  'what.level': 'change {name}’s level',
  'what.remove': 'remove {name}',
  'what.add': 'add {name}',
  older: 'This version of the Candela service has no audio mixes.',
  loading: 'Loading…',
});

/** A line: a dot in its colour and the text. @param {MixLine} l */
const line = (l) => html`<span class=${`settings-state ${l.kind || ''}`}>${l.text}</span>`;

/**
 * The stream mix of the Audio page: asks the service while its host shows,
 * and renders its rows.
 * @implements {ReactiveController}
 */
export class AudioMixes {
  /**
   * @param {import('../../base/element.js').CdElement & { extras?: import('./extras.js').AudioExtras }} host
   */
  constructor(host) {
    this.host = host;
    host.addController(this);
    /** `GET /api/mixes`, or null until it answers. @type {any} */
    this.mx = null;
    /** `GET /api/mixes/programs` while the window to add a channel is open. @type {any} */
    this.programs = null;
    this.error = '';
    /** When to ask again (ms); Infinity with an older service. */
    this.nextAt = 0;
    /** Changes on their way, and how many were sent: an answer asked for before one is left out. */
    this.changing = 0;
    this.sent = 0;
    /** The window to add a channel is open. */
    this.adding = false;
    /** @type {{ now: () => void } | null} */
    this.refresh = null;
  }

  hostConnected() {
    this.nextAt = 0;
    this.refresh = poll(() => this.#ask(), 500, this.host.life);
    poll(() => this.#readLevels(), LEVELS_EVERY, this.host.life);
  }

  /** Asks again now (the page opened, or the module was turned on). */
  now() {
    this.nextAt = 0;
    this.refresh?.now();
  }

  async #ask() {
    if (Date.now() < this.nextAt) return;
    this.nextAt = Date.now() + 1900;
    const sent = this.sent;
    let v;
    try {
      v = await api.get('/api/mixes');
    } catch (e) {
      if (/** @type {any} */ (e).missing) { this.nextAt = Infinity; this.mx = { missing: true }; this.host.requestUpdate(); return; }
      this.nextAt = Date.now() + 5000;
      this.error = t('couldntAsk', { why: /** @type {any} */ (e).message });
      this.host.requestUpdate();
      return;
    }
    if (!this.host.isConnected) return;
    this.error = '';
    if (!this.changing && sent === this.sent) this.mx = v;
    if (!mixesInstalled(v)) this.nextAt = Date.now() + 5000;
    this.host.requestUpdate();
  }

  async #readLevels() {
    if (!mixesInstalled(this.mx)) return;
    let levels;
    try {
      levels = await api.get('/api/mixes/levels');
    } catch {
      return;
    }
    this.paint(levels);
  }

  /** The bars at the levels now, without rendering. @param {unknown} levels */
  paint(levels) {
    for (const bar of /** @type {NodeListOf<HTMLElement>} */ (this.host.querySelectorAll('.mx-level[data-mix-level]'))) {
      const v = mixLevelOf(levels, bar.dataset.mixLevel ?? '');
      /** @type {HTMLElement} */ (bar.firstElementChild).style.transform = `scaleX(${v.toFixed(3)})`;
      setAttr(bar, 'aria-valuenow', String(Math.round(v * 100)));
    }
  }

  /**
   * Sends a change and takes the answer; only the newest change's answer is
   * taken. A toast says when it failed, or what it did (`done`).
   * @param {() => Promise<unknown>} fn @param {string} what  "change the stream level", for the toast
   * @param {string} [done]
   */
  async #change(fn, what, done = '') {
    this.changing += 1;
    const mine = ++this.sent;
    this.host.requestUpdate();
    let ok = false;
    try {
      const r = await fn();
      if (isObj(r) && mine === this.sent) this.mx = r;
      ok = true;
      if (done) toast(done, { kind: 'ok', timeout: 2500 });
    } catch (e) {
      toast(t('couldnt', { what, why: /** @type {any} */ (e).message }), { kind: 'error' });
    } finally {
      this.changing -= 1;
      this.nextAt = 0;
      this.host.requestUpdate();
    }
    return ok;
  }

  /** @param {string} id */
  #setMicrophone(id) {
    const name = microphoneChoices(this.mx).find((d) => d.id === id)?.name ?? '';
    this.#change(() => api.patch('/api/mixes', { microphone: id }), t('what.microphone'), id ? t('goesOut', { name }) : t('goesOutNone'));
  }

  /** @param {string} value  A choice of `outputChoices`. */
  #setOutput(value) {
    this.#change(() => api.patch('/api/mixes', outputBody(value)), t('what.output'),
      value === 'microphone' ? t('goesOutMic') : t('goesInto', { name: cableName(this.mx, value) }));
  }

  /**
   * A fader moved (let go) or a mute pressed.
   * @param {MixChannel} c @param {'stream' | 'monitor'} which @param {Partial<Fader>} change
   */
  #setFader(c, which, change) {
    // Shown at once; the answer follows.
    const list = Array.isArray(this.mx?.channels) ? this.mx.channels : [];
    this.mx = { ...this.mx, channels: list.map((/** @type {any} */ x) => (x.id === c.id ? { ...x, [which]: { ...x[which], ...change } } : x)) };
    this.#change(() => api.patch(`/api/mixes/channels/${encodeURIComponent(c.id)}`, { [which]: change }), t('what.level', { name: c.name }));
  }

  /** @param {MixChannel} c */
  #remove(c) {
    this.#change(() => api.del(`/api/mixes/channels/${encodeURIComponent(c.id)}`), t('what.remove', { name: c.name }), t('removed', { name: c.name }));
  }

  async #openAdd() {
    this.adding = true;
    this.programs = null;
    this.host.requestUpdate();
    try {
      this.programs = await api.get('/api/mixes/programs');
    } catch (e) {
      this.programs = { programs: [], error: /** @type {any} */ (e).message };
    }
    this.host.requestUpdate();
  }

  /** @param {Addable} a */
  async #add(a) {
    const ok = await this.#change(() => api.post('/api/mixes/channels', addBody(a)), t('what.add', { name: a.name }), t('added', { name: a.name }));
    if (ok) this.adding = false;
    this.host.requestUpdate();
  }

  /** One kind in the window to add a channel. @param {string} heading @param {string} text @param {Addable[]} list @param {string} empty */
  #addList(heading, text, list, empty) {
    return html`<section class="mx-add-group" aria-label=${heading}>
      <h3>${heading}</h3>
      ${text ? html`<p class="settings-muted">${text}</p>` : nothing}
      ${list.length ? html`<ul class="mx-add-list" role="list">${repeat(list, (a) => `${a.kind}:${a.id}`, (a) => html`<li data-add=${`${a.kind}:${a.id}`}>
          <span class="mx-add-text"><span>${a.name}</span><small class=${a.why ? 'settings-warn' : 'settings-muted'}>${a.why || [a.detail, a.playing ? t('playing') : ''].filter(Boolean).join(' · ')}</small></span>
          <cd-button small label=${t('addButton')} full-label=${t('addOne', { name: a.name })} ?disabled=${!!a.why || this.changing > 0}
            data-role=${`mx-add-${a.kind}-${a.id}`} @click=${() => this.#add(a)}></cd-button>
        </li>`)}</ul>`
        : html`<p class="settings-muted">${empty}</p>`}
    </section>`;
  }

  /** The window's body. */
  #addBody() {
    if (!this.programs) return html`<p class="settings-loading" role="status">${t('loading')}</p>`;
    const { apps, outputs, inputs } = addables(this.mx, this.programs);
    return html`<p class="settings-card-text">${t('addText')}</p>
      ${typeof this.programs.error === 'string' ? html`<cd-note tone="bad" text=${this.programs.error}></cd-note>` : nothing}
      <div class="mx-add">
        ${this.#addList(t('programs'), '', apps, t('noPrograms'))}
        ${this.#addList(t('outputs'), t('outputsText'), outputs, t('none'))}
        ${this.#addList(t('inputs'), t('inputsText'), inputs, t('none'))}
      </div>`;
  }

  /* ─── The overview's parts ─── */

  /** Whether the stream mix can be used (the module on and the service answered). */
  installed() {
    return mixesInstalled(this.mx);
  }

  /** The microphone the stream mix goes out of (into a cable: whose voice goes in), or ''. */
  voiceId() {
    return mixesInstalled(this.mx) ? microphoneOf(this.mx) : '';
  }

  /** The channels of the stream mix. */
  channels() {
    return mixesInstalled(this.mx) ? channelsOf(this.mx) : [];
  }

  /** The channels' program files (the programs in the stream mix). */
  channelPrograms() {
    return this.channels().filter((c) => c.kind === 'app').map((c) => c.source);
  }

  /** Add channel, for the Programs head; nothing without the stream mix. */
  addButton() {
    if (!mixesInstalled(this.mx)) return nothing;
    const max = typeof this.mx.max_channels === 'number' ? this.mx.max_channels : 16;
    return html`<cd-button small ghost icon="plus" label=${t('add')} ?disabled=${!here() || this.channels().length >= max} data-role="mx-add"
      @click=${() => this.#openAdd()}></cd-button>`;
  }

  /** Makes a program only you hear a channel of the stream mix. @param {{ exe: string, name: string }} p */
  addProgram(p) {
    return this.#add(/** @type {Addable} */ ({ kind: 'app', id: p.exe, name: p.name, detail: '', why: '', playing: false }));
  }

  /** The window to add a channel. */
  dialog() {
    return html`<cd-dialog wide cls="mx-dialog" heading=${t('addTitle')} ?open=${this.adding} .body=${() => (this.adding ? this.#addBody() : nothing)}
      @close=${(/** @type {Event} */ e) => { if (e.target === e.currentTarget) { this.adding = false; this.host.requestUpdate(); } }}></cd-dialog>`;
  }

  /**
   * A channel as a row of Programs: its picture, name and what it is (why it
   * stands as it does while it isn't simply in the mix), its level, Me and
   * Stream, its tag's and state's chips, its ⋯.
   * @param {MixChannel} c @param {boolean} off
   */
  #channel(c, off) {
    const programs = this.host.extras?.programs;
    const p = programs?.programFor(c) ?? null;
    /** The channel's actions, for its ⋯ and its right click. @type {import('../../kit/menu.js').Actions} */
    const menu = {
      name: c.name,
      items: () => [
        ...(p && programs ? programs.menuItems(p) : []),
        ...(p ? [{ separator: /** @type {const} */ (true) }] : []),
        { label: t('remove'), icon: 'trash', danger: true, value: 'remove', run: () => this.#remove(c) },
      ],
    };
    const warn = c.chip.tone !== 'ok' && !!c.why;
    const sub = warn ? c.why : c.detail;
    return html`<li class=${`au-row mx-channel mx-kind-${c.kind}`} data-channel=${c.id} ${actions(off ? null : menu)}>
      <div class="au-name">
        ${avatar({ kind: c.kind, name: c.name, src: c.kind === 'app' ? programs?.iconOf(c.source) ?? '' : '' })}
        <span class="au-text"><span class="au-title" title=${c.name}>${c.name}</span>
          <small class=${`mx-why ${c.chip.tone === 'bad' && warn ? 'settings-warn' : 'settings-muted'}`} title=${sub}>${sub}</small></span>
      </div>
      <div class="au-level"><span class="audio-level mx-level" data-mix-level=${channelKey(c.id)} role="meter" aria-label=${t('levelOf', { name: c.name })}
        aria-valuemin="0" aria-valuemax="100" aria-valuenow="0"><span></span></span></div>
      <div class="au-me">${c.monitor ? fader({
        which: 'monitor', label: t('monitorOf', { name: c.name }), muteLabel: t('muteMonitor', { name: c.name }), f: c.monitor, off,
        role: `mx-monitor-${c.id}`, muteRole: `mx-monitor-mute-${c.id}`,
        onLevel: (level) => this.#setFader(c, 'monitor', { level }), onMute: () => this.#setFader(c, 'monitor', { muted: !c.monitor?.muted }),
      }) : noFader('monitor', c.kind === 'output' ? t('noMonitorOutput') : t('noMonitorInput'))}</div>
      <div class="au-stream">${fader({
        which: 'stream', label: t('streamOf', { name: c.name }), muteLabel: t('muteStream', { name: c.name }), f: c.stream, off,
        role: `mx-stream-${c.id}`, muteRole: `mx-stream-mute-${c.id}`,
        onLevel: (level) => this.#setFader(c, 'stream', { level }), onMute: () => this.#setFader(c, 'stream', { muted: !c.stream.muted }),
      })}</div>
      <div class="au-state">${programs?.tagChip(p) ?? nothing}${c.chip.tone === 'ok' ? nothing
        : html`<span class=${`audio-chip ${c.chip.tone}`} data-role="mx-chip" title=${c.why || nothing}>${c.chip.text}</span>`}</div>
      <div class="au-end">${moreMenu(menu, `mx-menu-${c.id}`, off)}</div>
    </li>`;
  }

  /** The channels as rows of Programs; nothing without the stream mix. */
  channelRows() {
    if (!mixesInstalled(this.mx)) return nothing;
    const off = !here();
    return repeat(channelsOf(this.mx), (c) => c.id, (c) => this.#channel(c, off));
  }

  /**
   * The Stream section's row, in the columns the page shares: how the stream
   * mix stands, the mix's level, the microphone it goes out of (into a cable:
   * whose voice goes in) and, once a cable is found, through what; "?" with
   * all it means. A note in its place while the service hasn't answered or
   * is too old; nothing without the module.
   */
  streamRow() {
    const mx = this.mx;
    if (mx?.missing) return html`<li class="au-row au-note"><cd-note text=${t('older')}></cd-note></li>`;
    if (!mx) {
      return html`<li class="au-row au-note">${this.error ? html`<cd-note tone="bad" text=${this.error}></cd-note>`
        : html`<p class="settings-loading" role="status">${t('loading')}</p>`}</li>`;
    }
    if (!mixesInstalled(mx)) return nothing;
    const off = !here();
    const choices = microphoneChoices(mx).map((d) => ({ value: d.id, label: d.name }));
    const toCable = outputOf(mx) === 'cable' ? cableOf(mx) : null;
    const outChoices = outputChoices(mx);
    const mixText = toCable ? t('cableMixText', { cable: toCable.name, out: toCable.recording || toCable.name }) : t('mixText');
    const st = streamLine(mx);
    return html`<li class="au-row au-stream-row" id="set-mixes">
      <div class="au-name">
        <span class="mx-avatar glyph stream" aria-hidden="true">${icon('capture')}</span>
        <span class="au-text" data-role="mx-state" title=${this.error || st.text}><span class="au-title">${t('mix')}${mx.backend === 'demo' ? html` <span class="audio-chip" title=${t('demo')}>${t('demoChip')}</span>` : nothing}</span>
          ${this.error || st.kind === 'warn' || st.kind === 'bad' ? html`<small class="au-line" data-role="mx-status">${this.error ? html`<span class="settings-warn">${this.error}</span>` : line(st)}</small>` : nothing}</span>
      </div>
      <div class="au-level"><span class="audio-level mx-level stream" data-mix-level=${MIX_KEY} role="meter" aria-label=${t('levelOf', { name: t('mix') })}
        aria-valuemin="0" aria-valuemax="100" aria-valuenow="0"><span></span></span></div>
      <div class="au-me au-field" id="setting-mix-microphone">
        <span class="au-key" aria-hidden="true">${toCable ? t('voiceMic') : t('micKey')}</span>
        <cd-select small label=${toCable ? t('voiceMic') : t('microphone')} hide-label .options=${choices} value=${microphoneOf(mx)} ?disabled=${off} data-role="mx-microphone"
          @change=${(/** @type {Event} */ e) => this.#setMicrophone(String(/** @type {any} */ (e.currentTarget).value))}></cd-select>
      </div>
      ${outChoices.length ? html`<div class="au-through au-field" id="setting-mix-output">
        <span class="au-key" aria-hidden="true">${t('through')}</span>
        <cd-select small label=${t('output')} hide-label .options=${outChoices} value=${outputChoice(mx)} ?disabled=${off} data-role="mx-output"
          @change=${(/** @type {Event} */ e) => this.#setOutput(String(/** @type {any} */ (e.currentTarget).value))}></cd-select>
      </div>` : nothing}
      <div class="au-end"><cd-help label=${t('routeAbout')} .text=${[mixText, toCable ? t('voiceMicText') : t('microphoneText'), ...(outChoices.length ? [t('outputText')] : []), t('channelsText'), t('addText')]}></cd-help></div>
    </li>`;
  }

  /** Under the Stream row: Windows too old for one program's sound, the line to install a cable. */
  streamNotes() {
    const mx = this.mx;
    if (!mixesInstalled(mx)) return nothing;
    return html`${captureProblem(mx) ? html`<cd-note tone="warn" text=${captureProblem(mx)} data-role="mx-app-capture"></cd-note>` : nothing}
      ${!outputChoices(mx).length && mx.cables_offered === true ? html`<p class="au-hint settings-muted" data-role="mx-cable-hint">${t('cableHint')}
        (<a href="#/modules/virtual_cable">${t('cableHintLink')}</a>).</p>` : nothing}`;
  }
}
