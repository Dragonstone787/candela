// @ts-check
// A microphone's test recording, a card of its own in its settings on the
// Audio page (`/api/micfx/test-recording`, docs/develop/api/microphone-tests.md), in view
// whatever is being set, in Simple and in Advanced: record, change a setting,
// record again, and compare. What Elgato's Sound Check, SteelSeries' Mic Test
// and NVIDIA Broadcast's test do, in Candela's way (docs/design/audio-apps.md).
//
// - **Record 5 s** (Stop while it records or plays), and "Then 5 s more with
//   the effects off, to compare" (every program recording the microphone hears
//   it untouched for those seconds, which its label says). Without Candela's
//   audio plugin on the microphone the take is the microphone as it is,
//   without Candela's effects, and there is nothing to compare.
// - One line that says what it does (recording, with the seconds left; kept
//   for how long; why it failed): always there, so nothing moves.
// - **This take** and **Last take**: each recording's waveform with a playhead,
//   Play / Pause, and With effects ⟷ Effects off, switched while it plays at
//   the same moment; this take and the last one compared the same way. The
//   takes play in the page (pages/audio/player.js) and stay there after the
//   service drops them (10 minutes) or another microphone records; each says
//   when it was made and what the effects were set to then. Both rows are
//   always there, a line in place of a take not made yet.
// - **Play on**: this window, or an output the service plays the take on (this
//   take only, while the service has it); **Delete** drops both.
//
// Shown where the service can record (`available`), on this PC, with the
// Audio effects module. Asked for every five seconds while a microphone's page
// shows, four times a second while it records or plays.

import { html, live, nothing, svg } from '../../base/lit.js';
import { api } from '../../lib/api.js';
import { isObj } from '../../lib/util.js';
import { audioView } from '../../lib/audio.js';
import { messages } from '../../lib/i18n.js';
import { outputChoices, peakText, recordingLine, recordingOf, takeName } from '../../lib/audio-apps.js';
import { clockOf, recordingId, sameRecording, settingsWords, wavePath } from '../../lib/takes.js';
import { poll } from '../../ui.js';
import { toast } from '../../kit/toast.js';
import '../../kit/button.js';
import '../../kit/help.js';
import '../../kit/segmented.js';
import '../../kit/select.js';
import { card } from '../settings/parts.js';
import { here } from '../settings/store.js';
import { TakePlayer, load, player, shelfOf } from './player.js';

/** @typedef {import('../../lib/micfx.js').FxDevice} FxDevice */
/** @typedef {import('./player.js').KeptSet} KeptSet */
/** @typedef {import('./player.js').KeptTake} KeptTake */
/** @typedef {import('./player.js').Slot} Slot */
/** @typedef {import('./player.js').TakeId} TakeId */
/** @typedef {import('../../base/lit.js').ReactiveController} ReactiveController */

/** The words of the card, in one place for translations; what the recording is doing is lib/audio-apps.js's. */
const t = messages('audio.test', {
  title: 'Test recording',
  help: 'Five seconds of what every app gets from this microphone, after Candela’s effects. Record, change a setting, record again: the last take stays to compare. While a take plays, With effects and Effects off (or this take and the last) switch at the same moment.',
  helpPlain: 'Five seconds of this microphone as it is, without Candela’s effects: its plugin isn’t on this microphone.',
  record: 'Record 5 s',
  recordFull: 'Record 5 seconds from this microphone',
  recordPlainFull: 'Record 5 seconds from this microphone, without Candela’s effects',
  recording: 'Recording…',
  stop: 'Stop',
  stopFull: 'Stop this recording (the takes kept here stay)',
  compare: 'Also 5 s with the effects off',
  compareWarn: 'For those 5 seconds every program recording this microphone (a call, a stream) hears it without effects. Say the same thing twice.',
  compareOff: 'Comparing needs the effects on.',
  idle: 'Say a few words.',
  needsPlugin: 'Without Candela’s plugin on it the take is the microphone as it is.',
  notRunning: 'The test records through Candela’s audio plugin, which doesn’t run on this microphone now.',
  other: 'Recording {name} now: this microphone’s takes stay here.',
  // The two rows: the recording made now, and the one before it.
  'row.now': 'This take',
  'row.before': 'Last take',
  empty: 'Nothing recorded yet.',
  loading: 'Reading the take…',
  failed: 'This take can’t be played in the page: play it on an output.',
  'playRow.now': 'Play this take',
  'playRow.before': 'Play last take',
  // {take}: with effects, effects off, as it is.
  'play.now': 'Play this take, {take}',
  'play.before': 'Play last take, {take}',
  'pause.now': 'Pause this take, {take}',
  'pause.before': 'Pause last take, {take}',
  'wave.now': 'Waveform of this take, {take}, {peak}',
  'wave.before': 'Waveform of last take, {take}, {peak}',
  'variant.now': 'Which take of this take',
  'variant.before': 'Which take of last take',
  'take.effects': 'With effects',
  'take.effects_off': 'Effects off',
  'take.plain': 'As it is',
  'in.effects': 'with effects',
  'in.effects_off': 'effects off',
  'in.plain': 'as it is',
  noOff: 'Tick “Also 5 s with the effects off” before recording to have this take.',
  playOn: 'Play on',
  here: 'This window',
  gone: 'The service no longer has this take: it plays in this window only.',
  delete: 'Delete',
  deleteFull: 'Delete the test recordings',
  deleted: 'The test recordings are deleted',
  couldntRecord: 'Couldn’t record: {why}',
  couldntStop: 'Couldn’t stop: {why}',
  couldntDelete: 'Couldn’t delete the test recording: {why}',
  couldntPlay: 'Couldn’t play the take: {why}',
});

/** How many bars a take's waveform has (the width of its picture). */
const BARS = 120;

/**
 * A microphone's test recording: asks the service while a device's page
 * shows, keeps the takes in the page, and renders the card.
 * @implements {ReactiveController}
 */
export class AudioTest {
  /**
   * @param {import('../../base/element.js').CdElement & { route?: string[], devices?: any,
   *   effects: import('./effects.js').AudioEffects }} host
   */
  constructor(host) {
    this.host = host;
    host.addController(this);
    /** `GET /api/micfx/test-recording`, or null until it answers (and with a service without it). @type {any} */
    this.tr = null;
    this.nextAt = 0;
    /** Whether the next recording has a take with the effects off. */
    this.compare = false;
    /** Where the takes play: `page` (this window), `default` or an output's id. */
    this.playOn = 'page';
    /** A request on its way. */
    this.busy = false;
    /** What the effects were set to when Record was pressed, by microphone. @type {Map<string, string>} */
    this.words = new Map();
    /** The take each recording shows (With effects or Effects off), by `mic:rec`: it stays as it moves to the last take. @type {Map<string, TakeId>} */
    this.chosen = new Map();
    /** @type {{ now: () => void } | null} */
    this.refresh = null;
    /** @type {(() => void) | null} */
    this.unlisten = null;
  }

  hostConnected() {
    this.nextAt = 0;
    this.refresh = poll(() => this.#ask(), 250, this.host.life);
    this.unlisten = player.listen(() => this.host.requestUpdate());
  }

  hostDisconnected() {
    this.unlisten?.();
    player.stop();
  }

  hostUpdated() {
    player.repaint();
  }

  /** Whether a device's settings are open (a microphone's may be). */
  #shown() {
    return !!audioView(this.host.route ?? []).device;
  }

  async #ask() {
    if (!this.#shown() || Date.now() < this.nextAt || this.busy || !here()) return;
    this.nextAt = Date.now() + 5000;
    let v;
    try {
      v = await api.get('/api/micfx/test-recording');
    } catch (e) {
      if (/** @type {any} */ (e).missing) this.nextAt = Infinity;
      return;
    }
    if (!this.host.isConnected || this.busy) return;
    this.#take(v);
  }

  /** Takes an answer: asked again soon while it records or plays; new takes kept in the page. @param {unknown} v */
  #take(v) {
    this.tr = v;
    const r = recordingOf(v);
    if (r && (r.state === 'recording' || r.state === 'playing')) this.nextAt = Date.now() + 240;
    if (r && r.microphone && r.takes.length && r.state !== 'recording') this.#keep(r.microphone, recordingId(v, Date.now()), r.takes, /** @type {any} */ (v).expires_in_ms);
    this.host.requestUpdate();
  }

  /**
   * Keeps a recording's takes in the page, once: the one kept before becomes
   * the last take, and the takes are read from their files.
   * @param {string} mic @param {string} rec @param {{ id: TakeId, name: string, url: string, peak: number | null }[]} takes @param {unknown} expires
   */
  #keep(mic, rec, takes, expires) {
    const shelf = shelfOf(mic);
    if (shelf.now && sameRecording(shelf.now.rec, rec)) return;
    const at = typeof expires === 'number' ? Date.now() - Math.max(0, 600000 - expires) : Date.now();
    /** @type {KeptSet} */
    const set = {
      rec, at, words: this.words.get(mic) ?? '',
      takes: takes.map((x) => ({ id: x.id, name: x.name, peak: x.peak, url: x.url, state: 'loading', buffer: null, peaks: [], seconds: 5 })),
    };
    this.words.delete(mic);
    if (shelf.now) shelf.before = shelf.now;
    shelf.now = set;
    for (const x of set.takes) load(x, () => this.host.requestUpdate());
  }

  /**
   * Sends a request about the recording and takes its answer.
   * @param {() => Promise<unknown>} fn @param {'couldntRecord' | 'couldntStop' | 'couldntDelete' | 'couldntPlay'} failed  The toast's text when it fails.
   */
  async #send(fn, failed) {
    this.busy = true;
    this.host.requestUpdate();
    try {
      const r = await fn();
      if (isObj(r)) this.#take(r);
    } catch (e) {
      toast(t(failed, { why: /** @type {any} */ (e).message }), { kind: 'error' });
    } finally {
      this.busy = false;
      this.nextAt = Math.min(this.nextAt, Date.now() + 240);
      this.host.requestUpdate();
    }
  }

  /** @param {string} mic @param {boolean} compare @param {boolean} plain */
  #record(mic, compare, plain) {
    player.pause();
    this.words.set(mic, plain ? takeName('plain') : settingsWords(this.host.effects.fx, mic));
    const body = plain ? { microphone: mic, plain: true } : compare ? { microphone: mic, compare: true } : { microphone: mic };
    this.#send(() => api.post('/api/micfx/test-recording', body), 'couldntRecord');
  }

  /** Stops the recording being made (the service drops it; the takes kept in the page stay). Not offered while a take plays on an output, which ends by itself. */
  #stop() {
    this.#send(async () => {
      await api.del('/api/micfx/test-recording');
      return api.get('/api/micfx/test-recording');
    }, 'couldntStop');
  }

  /** @param {string} mic */
  #delete(mic) {
    player.stop();
    const shelf = shelfOf(mic);
    shelf.now = null;
    shelf.before = null;
    const theirs = recordingOf(this.tr)?.microphone === mic;
    this.#send(async () => {
      if (theirs) await api.del('/api/micfx/test-recording');
      toast(t('deleted'), { kind: 'ok', timeout: 2500 });
      return theirs ? api.get('/api/micfx/test-recording') : null;
    }, 'couldntDelete');
  }

  /**
   * Plays or pauses a recording: in the page, or this take on an output.
   * @param {string} mic @param {Slot} slot @param {KeptSet} set @param {KeptTake} take
   */
  #playPause(mic, slot, set, take) {
    if (this.playOn !== 'page') {
      this.#send(() => api.post('/api/micfx/test-recording/play', { take: take.id, output: this.playOn }), 'couldntPlay');
      return;
    }
    if (player.isPlaying(mic, slot, set.rec)) player.pause();
    else player.play(mic, slot, set.rec, take);
  }

  /** Whether the service still has a kept recording (so it can play it on an output). @param {string} mic @param {KeptSet} set */
  #served(mic, set) {
    const r = recordingOf(this.tr);
    return !!r && r.microphone === mic && sameRecording(recordingId(this.tr, Date.now()), set.rec);
  }

  /**
   * Which take of a recording plays: With effects or Effects off (a take
   * without Candela's effects alone, "As it is"); the ones it hasn't are off,
   * and all of them while there is no recording (`pick` null).
   * @param {TakeId[]} ids @param {TakeId[]} has @param {TakeId} value @param {Slot} slot
   * @param {((id: TakeId) => void) | null} pick
   */
  #variants(ids, has, value, slot, pick) {
    return html`<cd-segmented small class="tk-variants" label=${t(`variant.${slot}`)} hide-label data-role=${`afx-test-variant-${slot}`}
      .options=${ids.map((id) => ({ value: id, label: t(`take.${id}`), disabled: !has.includes(id), title: !pick || has.includes(id) ? undefined : t('noOff') }))}
      .value=${live(value)} ?disabled=${!pick}
      @change=${(/** @type {Event} */ e) => pick?.(/** @type {TakeId} */ (String(/** @type {any} */ (e.currentTarget).value)))}></cd-segmented>`;
  }

  /**
   * A recording's row: its name, when and how it was made, Play, the waveform
   * of the take chosen with its playhead, and the choice of take. A line in
   * the same place while there is none (or while this one records).
   * @param {FxDevice} dev @param {Slot} slot @param {KeptSet | null} set
   * @param {{ recording: boolean, elapsed: number, seconds: number, plain: boolean }} now  `plain`: takes without Candela's effects.
   */
  #row(dev, slot, set, now) {
    const title = t(`row.${slot}`);
    const recording = slot === 'now' && now.recording;
    if (!set || recording) {
      const share = recording ? Math.min(1, now.elapsed / 1000 / Math.max(1, now.seconds)) : 0;
      // The same parts as a take's, off, so nothing moves once there is one.
      return html`<li class="tk-set tk-none" data-slot=${slot}>
        <div class="tk-set-line"><b>${title}</b><small class="settings-muted">${t(recording ? 'recording' : 'empty')}</small></div>
        <div class="tk-set-row">
          <cd-button small icon-only icon="play" label=${t(`playRow.${slot}`)} disabled></cd-button>
          <div class="tk-wave" aria-hidden="true"><span class="tk-progress" .style=${`--p: ${share.toFixed(3)}`}></span></div>
          ${this.#variants(now.plain ? ['plain'] : ['effects', 'effects_off'], [], now.plain ? 'plain' : 'effects', slot, null)}
        </div>
      </li>`;
    }
    const key = TakePlayer.key(dev.id, slot, set.rec);
    const chosenId = this.chosen.get(`${dev.id}:${set.rec}`);
    const take = set.takes.find((x) => x.id === chosenId) ?? set.takes[0];
    const said = { take: t(`in.${take.id}`), peak: peakText(take.peak) };
    const playing = player.isPlaying(dev.id, slot, set.rec);
    const onOutput = this.playOn !== 'page';
    const served = this.#served(dev.id, set);
    const canPlay = onOutput ? served && !this.busy : take.state === 'ready';
    const meta = [clockOf(set.at), set.words].filter(Boolean).join(' · ');
    const variants = this.#variants(set.takes[0]?.id === 'plain' ? ['plain'] : ['effects', 'effects_off'], set.takes.map((x) => x.id), take.id, slot,
      (/** @type {TakeId} */ next) => {
        this.chosen.set(`${dev.id}:${set.rec}`, next);
        const other = set.takes.find((x) => x.id === next);
        if (other && player.isPlaying(dev.id, slot, set.rec)) player.play(dev.id, slot, set.rec, other);
        this.host.requestUpdate();
      });
    return html`<li class="tk-set" data-slot=${slot} data-take=${take.id}>
      <div class="tk-set-line"><b>${title}</b><small class="settings-muted" title=${meta}>${meta}</small>
        <small class="tk-peak settings-muted">${take.state === 'failed' && !onOutput ? t('failed') : take.state === 'loading' ? t('loading') : said.peak}</small></div>
      <div class="tk-set-row">
        <cd-button small icon-only icon=${playing ? 'pause' : 'play'} label=${t(`${playing ? 'pause' : 'play'}.${slot}`, said)}
          title=${onOutput && !served ? t('gone') : nothing} ?disabled=${!canPlay} data-role=${`afx-test-play-${slot}`}
          @click=${() => this.#playPause(dev.id, slot, set, take)}></cd-button>
        <div class=${`tk-wave${playing ? ' playing' : ''}`} data-key=${key} data-seconds=${String(take.seconds)} role="img" aria-label=${t(`wave.${slot}`, said)}
          data-role=${`afx-test-wave-${slot}`}
          @click=${(/** @type {MouseEvent} */ e) => {
            const box = /** @type {HTMLElement} */ (e.currentTarget).getBoundingClientRect();
            if (take.state === 'ready') player.seek(dev.id, slot, set.rec, take, ((e.clientX - box.left) / Math.max(1, box.width)) * take.seconds);
          }}>
          ${take.peaks.length ? svg`<svg class="tk-svg" viewBox=${`0 0 ${BARS} 2`} preserveAspectRatio="none" aria-hidden="true"><path d=${wavePath(take.peaks)}></path></svg>` : nothing}
          <span class="tk-playhead" aria-hidden="true"></span>
        </div>
        ${variants}
      </div>
    </li>`;
  }

  /**
   * The card on a microphone's page; nothing where the service can't record,
   * from another computer, or for a microphone that isn't connected.
   * @param {FxDevice} dev
   */
  card(dev) {
    const r = recordingOf(this.tr);
    if (!r || !here() || !dev.connected) return nothing;
    const fx = this.host.effects.fx;
    const pluginOn = fx?.host?.demo === true || dev.plugin?.state === 'running';
    // Without the plugin on it: the microphone as it is, without Candela's effects.
    const plain = fx?.host?.demo !== true && dev.plugin?.added !== true;
    const mine = r.microphone === dev.id;
    const active = mine && (r.state === 'recording' || r.state === 'playing');
    const othersBusy = !mine && (r.state === 'recording' || r.state === 'playing');
    const canCompare = pluginOn && dev.enabled && !plain;
    const compare = this.compare && canCompare;
    const shelf = shelfOf(dev.id);
    let line = t('idle');
    /** @type {'' | 'warn'} */
    let tone = '';
    if (mine && r.state !== 'idle') {
      line = recordingLine(r) || t('idle');
      if (r.state === 'failed') tone = 'warn';
    } else if (othersBusy) {
      line = t('other', { name: this.host.devices?.inputs?.find?.((/** @type {any} */ d) => d?.id === r.microphone)?.name ?? '' });
    } else if (!pluginOn && !plain) {
      line = t('notRunning');
      tone = 'warn';
    } else if (plain) line = t('needsPlugin');
    const playOptions = [{ value: 'page', label: t('here') }, ...outputChoices(this.host.devices, null).map((c) => ({ ...c, value: c.value || 'default' }))];
    const now = { recording: mine && r.state === 'recording', elapsed: r.elapsed, seconds: r.seconds * (r.compare ? 2 : 1), plain };
    const head = html`<div class="tk-head">
      <label class=${`kit-check tk-compare${canCompare ? '' : ' off'}`} title=${t(canCompare ? 'compareWarn' : plain ? 'needsPlugin' : 'compareOff')}>
        <input type="checkbox" .checked=${live(compare)} ?disabled=${!canCompare || active}
          data-role="afx-test-compare" @change=${(/** @type {Event} */ e) => { this.compare = /** @type {HTMLInputElement} */ (e.currentTarget).checked; this.host.requestUpdate(); }}>
        <span>${t('compare')}</span></label>
      ${now.recording ? html`<cd-button class="tk-record" small label=${t('stop')} full-label=${t('stopFull')} data-role="afx-test-stop" ?disabled=${this.busy} @click=${() => this.#stop()}></cd-button>`
        : html`<cd-button class="tk-record" small primary icon="mic" label=${t('record')} full-label=${t(plain ? 'recordPlainFull' : 'recordFull')} busy-label=${t('recording')}
          ?busy=${this.busy} ?disabled=${!(pluginOn || plain) || this.busy || othersBusy || active} data-role="afx-test-record" @click=${() => this.#record(dev.id, compare, plain)}></cd-button>`}
    </div>`;
    const body = html`<div class="tk" data-role="afx-test" data-mic=${dev.id}>
      ${head}
      <p class=${`tk-line${tone ? ` settings-${tone}` : ' settings-muted'}`} role="status" data-role="afx-test-state" title=${compare && !active ? t('compareWarn') : nothing}>${compare && !active && line === t('idle') ? t('compareWarn') : line}</p>
      <ul class="tk-sets" role="list">
        ${this.#row(dev, 'now', shelf.now, now)}
        ${this.#row(dev, 'before', shelf.before, now)}
      </ul>
      <div class="tk-foot">
        <cd-select small label=${t('playOn')} .options=${playOptions} value=${this.playOn} data-role="afx-test-output"
          @change=${(/** @type {Event} */ e) => { this.playOn = String(/** @type {any} */ (e.currentTarget).value); player.pause(); this.host.requestUpdate(); }}></cd-select>
        <cd-button small ghost icon="trash" label=${t('delete')} full-label=${t('deleteFull')} ?disabled=${this.busy || active || (!shelf.now && !shelf.before && !mine)}
          data-role="afx-test-delete" @click=${() => this.#delete(dev.id)}></cd-button>
      </div>
    </div>`;
    return card(t('title'), body, { level: 3, id: 'set-afx-test', help: t(plain ? 'helpPlain' : 'help') });
  }
}
