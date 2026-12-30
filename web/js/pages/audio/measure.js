// @ts-check
// "Set up by measuring" in a microphone's settings on the Audio page,
// in Simple (`/api/micfx/measure`, docs/develop/api/microphone-tests.md): four seconds of the room
// ("Stay quiet"), six of the voice ("Talk normally"), both before any of
// Candela's effects, and what to set from them, shown before anything changes:
// the microphone's own gain (set by Apply where Candela sets it; otherwise
// which way to turn the dial, or what to set in Wave Link), the automatic
// volume, the noise removal's strength and the gate. Apply sends it as one
// change, which the toast's Undo takes back whole (the gain too); Cancel
// forgets it. A voice too close to the room says so: no setting fixes that.
//
// Every part has its place from the start (the line, the bar, the four rows,
// the buttons), so nothing moves or changes size while it measures. Asked for
// every five seconds while a microphone's page shows, four times a second while
// it measures; on this PC, with the Audio effects module, where the service can
// record.

import { html, nothing } from '../../base/lit.js';
import { api } from '../../lib/api.js';
import { audioView } from '../../lib/audio.js';
import { messages } from '../../lib/i18n.js';
import { isObj } from '../../lib/util.js';
import { ADVICE, adviceLabel, adviceRows, applyOf, gainWords, levelsLine, measureLine, measureOf, tooFarWords } from '../../lib/who-hears.js';
import { poll } from '../../ui.js';
import { toast } from '../../kit/toast.js';
import '../../kit/button.js';
import { card } from '../settings/parts.js';
import { here } from '../settings/store.js';

/** @typedef {import('../../lib/micfx.js').FxDevice} FxDevice */
/** @typedef {import('../../lib/who-hears.js').Measure} Measure */
/** @typedef {import('../../base/lit.js').ReactiveController} ReactiveController */

/** The words of the card, in one place for translations; the result's are lib/who-hears.js's. */
const t = messages('audio.measure', {
  title: 'Set up by measuring',
  help: 'Ten seconds: four of quiet, then six of you talking as you do in a call, both before any of Candela’s effects. Then it suggests the microphone’s gain, the volume, the noise removal and the gate. Nothing changes until you apply it.',
  idle: 'Quiet for 4 s, then talk for 6 s.',
  bypass: 'For those ten seconds, programs recording this microphone hear it without effects.',
  other: 'Measuring {name} now.',
  measure: 'Measure',
  measureFull: 'Measure the room and your voice on this microphone',
  again: 'Measure again',
  stop: 'Stop',
  stopFull: 'Stop measuring',
  apply: 'Apply',
  applyFull: 'Apply these settings to this microphone',
  cancel: 'Cancel',
  cancelFull: 'Forget this measurement; nothing changes',
  applied: 'Applied: Undo in the message takes it back.',
  done: 'Set up from the measurement for {name}',
  couldntMeasure: 'Couldn’t measure: {why}',
  couldntStop: 'Couldn’t stop: {why}',
});

/** What a row says before there is a result. */
const PENDING = '—';

/**
 * A microphone's "Set up by measuring": asks the service while a device's
 * page shows and renders the card.
 * @implements {ReactiveController}
 */
export class AudioMeasure {
  /**
   * @param {import('../../base/element.js').CdElement & { route?: string[], devices?: any,
   *   effects: import('./effects.js').AudioEffects }} host
   */
  constructor(host) {
    this.host = host;
    host.addController(this);
    /** `GET /api/micfx/measure` read, or null until it answers. @type {Measure | null} */
    this.m = null;
    this.nextAt = 0;
    /** A request on its way. */
    this.busy = false;
    /** The result applied (by its microphone), so Apply is off until it measures again. */
    this.applied = '';
  }

  hostConnected() {
    this.nextAt = 0;
    poll(() => this.#ask(), 250, this.host.life);
  }

  async #ask() {
    if (!audioView(this.host.route ?? []).device || Date.now() < this.nextAt || this.busy || !here()) return;
    this.nextAt = Date.now() + 5000;
    let v;
    try {
      v = await api.get('/api/micfx/measure');
    } catch (e) {
      if (/** @type {any} */ (e).missing) this.nextAt = Infinity;
      return;
    }
    if (!this.host.isConnected || this.busy) return;
    this.#take(v);
  }

  /** @param {unknown} v */
  #take(v) {
    const m = measureOf(v);
    if (!m) return;
    this.m = m;
    if (m.state === 'quiet' || m.state === 'voice') this.nextAt = Date.now() + 240;
    this.host.requestUpdate();
  }

  /** @param {() => Promise<unknown>} fn @param {'couldntMeasure' | 'couldntStop'} failed  What to say when it doesn't work. */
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

  /** @param {string} mic */
  #start(mic) {
    this.applied = '';
    this.#send(() => api.post('/api/micfx/measure', { microphone: mic }), 'couldntMeasure');
  }

  #forget() {
    this.applied = '';
    this.#send(async () => {
      await api.del('/api/micfx/measure');
      return api.get('/api/micfx/measure');
    }, 'couldntStop');
  }

  /** @param {FxDevice} dev @param {NonNullable<Measure['result']>} r */
  async #apply(dev, r) {
    const { change, undoAlso } = applyOf(r);
    this.busy = true;
    this.host.requestUpdate();
    const ok = await this.host.effects.change('input', dev.id, 'afx-measure', change, t('done', { name: dev.name }), true, undoAlso);
    this.busy = false;
    if (ok) this.applied = dev.id;
    this.host.requestUpdate();
  }

  /**
   * The card on a microphone's page in Simple; nothing where the service
   * can't measure, from another computer, or for a microphone that isn't
   * connected.
   * @param {FxDevice} dev
   */
  card(dev) {
    const m = this.m;
    if (!m || !m.available || !here() || !dev.connected) return nothing;
    const mine = m.microphone === dev.id;
    const measuring = m.state === 'quiet' || m.state === 'voice';
    const othersBusy = measuring && !mine;
    const r = mine && m.state === 'done' ? m.result : null;
    const added = dev.plugin?.added === true;
    let line = t('idle');
    /** @type {'' | 'warn' | 'ok'} */
    let tone = '';
    let share = 0;
    if (mine && (measuring || m.state === 'failed')) {
      const l = measureLine(m);
      line = l.text;
      share = m.state === 'voice' ? 0.4 + 0.6 * l.share : m.state === 'quiet' ? 0.4 * l.share : 0;
      if (m.state === 'failed') tone = 'warn';
    } else if (othersBusy) {
      line = t('other', { name: this.host.devices?.inputs?.find?.((/** @type {any} */ d) => d?.id === m.microphone)?.name ?? '' });
    } else if (r) {
      line = this.applied === dev.id ? t('applied') : levelsLine(r);
      tone = this.applied === dev.id ? 'ok' : '';
      share = 1;
    } else if (added && dev.enabled) line = `${t('idle')} ${t('bypass')}`;
    const rows = r ? adviceRows(r) : ADVICE.map((key) => ({ key, label: adviceLabel(key), value: PENDING }));
    const verdict = r?.tooFar ? tooFarWords(r) : '';
    const canApply = !!r && !r.tooFar && !this.busy && this.applied !== dev.id && (Object.keys(applyOf(r).change).length > 0 || gainWords(r).sets);
    const phase = mine && measuring ? m.state : r ? 'done' : 'idle';
    const body = html`<div class="ms" data-role="afx-measure" data-mic=${dev.id} data-state=${phase}>
      <p class=${`ms-line${tone === 'warn' ? ' settings-warn' : tone === 'ok' ? ' settings-state ok' : ' settings-muted'}`} role="status" data-role="afx-measure-state" title=${line}>${line}</p>
      <div class="ms-bar" aria-hidden="true"><span class="ms-quiet"></span><span class="ms-voice"></span><span class="ms-progress" .style=${`--p: ${share.toFixed(3)}`}></span></div>
      <dl class="ms-rows">
        ${rows.map((x) => html`<div class="ms-row" data-key=${x.key}><dt>${x.label}</dt><dd title=${x.value}>${x.value}</dd></div>`)}
      </dl>
      <p class=${`ms-verdict${verdict ? ' settings-warn' : ''}`} data-role="afx-measure-verdict" title=${verdict}>${verdict}</p>
      <div class="ms-foot">
        ${mine && measuring
          ? html`<cd-button class="ms-go" small label=${t('stop')} full-label=${t('stopFull')} data-role="afx-measure-stop" ?disabled=${this.busy} @click=${() => this.#forget()}></cd-button>`
          : html`<cd-button class="ms-go" small ?primary=${!r} icon="mic" label=${t(r ? 'again' : 'measure')} full-label=${t('measureFull')}
            ?busy=${this.busy && !r} ?disabled=${this.busy || othersBusy} data-role="afx-measure-start" @click=${() => this.#start(dev.id)}></cd-button>`}
        <span class="ms-actions">
          <cd-button small ghost label=${t('cancel')} full-label=${t('cancelFull')} ?disabled=${!r || this.busy} data-role="afx-measure-cancel" @click=${() => this.#forget()}></cd-button>
          <cd-button small ?primary=${!!r} label=${t('apply')} full-label=${t('applyFull')} ?disabled=${!canApply} data-role="afx-measure-apply"
            @click=${() => r && this.#apply(dev, r)}></cd-button>
        </span>
      </div>
    </div>`;
    return card(t('title'), body, { level: 3, id: 'set-afx-measure', help: t('help') });
  }
}
