// @ts-check
// The test recording's takes played in the page (pages/audio/test.js): read
// from the service's WAV files (`GET /api/micfx/test-recording/<take>.wav`)
// into the page's memory and played with the Web Audio API, so they play at
// once and every time, need nothing from the page's content security policy
// (no media address), and stay after the service drops them.
//
// - `SHELF`: the takes kept, by microphone: the take now and the one before
//   it, each with when it was made and what the effects were set to then. It
//   lives with the page's scripts, so leaving the Audio page and coming back
//   keeps them.
// - `player`: one player for the whole page. Play, Pause (it keeps where it
//   was), and another take played while one plays carries on at the same
//   moment, so "With effects" and "Effects off", or this take and the one
//   before, are compared by switching (A/B). Where it is shows as the
//   playhead over the take's waveform, moved without rendering anything.

import { parseWav, peaksOf } from '../../lib/takes.js';

/** @typedef {'effects' | 'effects_off' | 'plain'} TakeId */
/** @typedef {'now' | 'before'} Slot */

/**
 * A take kept in the page.
 * @typedef {object} KeptTake
 * @property {TakeId} id
 * @property {string} name
 * @property {number | null} peak  Its loudest moment (dB below full scale), as the service said.
 * @property {string} url
 * @property {'loading' | 'ready' | 'failed'} state
 * @property {AudioBuffer | null} buffer
 * @property {number[]} peaks  Its waveform.
 * @property {number} seconds
 */

/**
 * A recording kept: its takes, which recording of the service's it was, when
 * it was made and what the effects were set to then ('' when unknown).
 * @typedef {{ rec: string, at: number, words: string, takes: KeptTake[] }} KeptSet
 */

/** The takes kept, by microphone. @type {Map<string, { now: KeptSet | null, before: KeptSet | null }>} */
export const SHELF = new Map();

/** A microphone's kept takes. @param {string} mic */
export function shelfOf(mic) {
  let s = SHELF.get(mic);
  if (!s) {
    s = { now: null, before: null };
    SHELF.set(mic, s);
  }
  return s;
}

/**
 * Reads a take's WAV file into the page: its samples as an AudioBuffer and its
 * waveform. `done` is called once it is ready or failed.
 * @param {KeptTake} t @param {() => void} done
 */
export async function load(t, done) {
  try {
    const r = await fetch(t.url, { cache: 'no-store', credentials: 'same-origin' });
    if (!r.ok) throw new Error(`HTTP ${r.status}`);
    const pcm = parseWav(await r.arrayBuffer());
    if (!pcm || !pcm.samples.length) throw new Error('not a WAV file this page reads');
    const buffer = new AudioBuffer({ length: pcm.samples.length, sampleRate: pcm.rate, numberOfChannels: 1 });
    buffer.copyToChannel(pcm.samples, 0);
    t.buffer = buffer;
    t.peaks = peaksOf(pcm.samples);
    t.seconds = pcm.samples.length / pcm.rate;
    t.state = 'ready';
  } catch {
    t.state = 'failed';
  }
  done();
}

/**
 * What plays now: the microphone, the recording (its slot and `rec`), the take,
 * and where in it.
 * @typedef {{ mic: string, slot: Slot, rec: string, take: TakeId, startedAt: number, offset: number, seconds: number }} Playing
 */

/** The page's one player of kept takes. */
class TakePlayer {
  /** @type {AudioContext | null} */
  #ctx = null;
  /** @type {AudioBufferSourceNode | null} */
  #source = null;
  /** @type {Playing | null} */
  playing = null;
  /** Where each recording was paused, by `mic:slot:rec` (seconds). @type {Map<string, number>} */
  #paused = new Map();
  /** Told when playing starts or stops. @type {Set<() => void>} */
  #listeners = new Set();
  #frame = 0;

  /** @param {() => void} fn */
  listen(fn) {
    this.#listeners.add(fn);
    return () => this.#listeners.delete(fn);
  }

  #tell() {
    for (const fn of this.#listeners) fn();
  }

  /** The key of a recording's place. @param {string} mic @param {Slot} slot @param {string} rec */
  static key(mic, slot, rec) {
    return `${mic}:${slot}:${rec}`;
  }

  /** Where the playing take is (seconds), or where a recording was paused. @param {string} [key] */
  position(key) {
    const p = this.playing;
    if (p && this.#ctx && (!key || key === TakePlayer.key(p.mic, p.slot, p.rec))) return Math.min(p.seconds, p.offset + this.#ctx.currentTime - p.startedAt);
    return key ? this.#paused.get(key) ?? 0 : 0;
  }

  /** Whether that recording plays now. @param {string} mic @param {Slot} slot @param {string} rec */
  isPlaying(mic, slot, rec) {
    const p = this.playing;
    return !!p && p.mic === mic && p.slot === slot && p.rec === rec;
  }

  /**
   * Plays a take: from where its recording was paused, or, while another take
   * plays, from the moment that one is at (A/B).
   * @param {string} mic @param {Slot} slot @param {string} rec @param {KeptTake} take
   */
  async play(mic, slot, rec, take) {
    if (!take.buffer) return;
    const was = this.playing;
    const key = TakePlayer.key(mic, slot, rec);
    let from = was ? this.position() : this.#paused.get(key) ?? 0;
    if (from >= take.seconds - 0.05) from = 0;
    this.#halt();
    if (!this.#ctx) this.#ctx = new AudioContext({ latencyHint: 'interactive' });
    const ctx = this.#ctx;
    if (ctx.state === 'suspended') await ctx.resume();
    const src = ctx.createBufferSource();
    src.buffer = take.buffer;
    src.connect(ctx.destination);
    src.onended = () => {
      if (this.#source !== src) return;
      this.#source = null;
      this.#paused.delete(key);
      this.playing = null;
      this.#paint();
      this.#tell();
    };
    src.start(0, from);
    this.#source = src;
    this.playing = { mic, slot, rec, take: take.id, startedAt: ctx.currentTime, offset: from, seconds: take.seconds };
    this.#paused.delete(key);
    this.#tick();
    this.#tell();
  }

  /** Pauses: the recording plays on from there next time. */
  pause() {
    const p = this.playing;
    if (!p) return;
    this.#paused.set(TakePlayer.key(p.mic, p.slot, p.rec), this.position());
    this.#halt();
    this.#paint();
    this.#tell();
  }

  /** Stops whatever plays (leaving the page), forgetting where. */
  stop() {
    this.#halt();
    this.#paused.clear();
    this.#tell();
  }

  /** Moves a recording's place (a click on its waveform): playing, it plays on from there. @param {string} mic @param {Slot} slot @param {string} rec @param {KeptTake} take @param {number} at  Seconds. */
  seek(mic, slot, rec, take, at) {
    const key = TakePlayer.key(mic, slot, rec);
    this.#paused.set(key, Math.max(0, Math.min(take.seconds, at)));
    if (this.isPlaying(mic, slot, rec)) {
      this.#halt();
      this.play(mic, slot, rec, take);
    } else this.#paint();
  }

  #halt() {
    const src = this.#source;
    this.#source = null;
    this.playing = null;
    cancelAnimationFrame(this.#frame);
    if (src) {
      src.onended = null;
      try { src.stop(); } catch { /* already ended */ }
    }
  }

  #tick() {
    cancelAnimationFrame(this.#frame);
    const step = () => {
      this.#paint();
      if (this.playing) this.#frame = requestAnimationFrame(step);
    };
    this.#frame = requestAnimationFrame(step);
  }

  /** Moves every playhead in the page to where its recording is, without rendering. */
  #paint() {
    for (const el of /** @type {NodeListOf<HTMLElement>} */ (document.querySelectorAll('.tk-wave[data-key]'))) {
      const key = el.dataset.key ?? '';
      const seconds = Number(el.dataset.seconds) || 1;
      const at = this.position(key);
      const head = /** @type {HTMLElement | null} */ (el.querySelector('.tk-playhead'));
      if (head) head.style.transform = `translateX(${((100 * at) / seconds).toFixed(2)}cqw)`;
    }
  }

  /** Puts the playheads where they are, after the page drew new waveforms. */
  repaint() {
    this.#paint();
  }
}

/** The page's player. */
export const player = new TakePlayer();
export { TakePlayer };
