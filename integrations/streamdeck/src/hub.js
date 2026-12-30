// What every Candela key on the Stream Deck shares: Candela's state, read every
// 2 seconds while at least one key is visible (and not at all otherwise), each
// key's picture redrawn only when it changes, and the requests keys and dials
// send. It knows nothing of the Stream Deck SDK, so tests can drive it.

import { dialAction, dialFeedback, face, keySvg, pressAction, svgUrl, wantedSensors } from './logic.js';

/** How often Candela's state is read while keys are visible. */
export const POLL_MS = 2000;
/** How often Candela is looked for while it can't be found. */
export const AWAY_POLL_MS = 5000;

/**
 * @typedef {object} Shown  A key or dial on the Stream Deck.
 * @property {string} kind  `lighting`, `brightness`, `profile`, `cooling` or `value`.
 * @property {any} action  The SDK's action: `setImage`, `setFeedback`, `showAlert`.
 * @property {Record<string, any>} settings
 * @property {boolean} dial  A dial of a Stream Deck +.
 * @property {string | null} drawn  What it shows now, so it isn't sent again.
 */

export class Hub {
  /**
   * @param {{ call(method: string, path: string, body?: unknown): Promise<any> }} candela
   * @param {{ pollMs?: number, awayPollMs?: number, log?: (msg: string) => void }} [o]
   */
  constructor(candela, { pollMs = POLL_MS, awayPollMs = AWAY_POLL_MS, log = () => {} } = {}) {
    this.candela = candela;
    this.pollMs = pollMs;
    this.awayPollMs = awayPollMs;
    this.log = log;
    /** @type {Map<string, Shown>} */
    this.keys = new Map();
    /** `GET /api/quick`, null while Candela can't be reached. */
    this.view = null;
    /** @type {ReturnType<typeof setTimeout> | null} */
    this.timer = null;
    /** @type {Promise<void> | null} */
    this.reading = null;
    this.again = false;
    /** Goes up when a request that changes something starts and when it ends
     * (odd while one runs), so a read that overlapped one is dropped rather than
     * shown: it may hold the state from before. */
    this.changes = 0;
    /** Requests that change something go one at a time, in the order of the presses. */
    this.queue = Promise.resolve();
    /** While a dial's request runs: the brightness it asked for, and the latest
     * one turning has asked for since (sent when the one running is done). */
    this.dial = { target: null, next: null, busy: false };
  }

  /** A key or dial came into view. */
  appear(id, kind, action, settings, dial) {
    const key = { kind, action, settings: settings || {}, dial: !!dial, drawn: null };
    this.keys.set(id, key);
    this.draw(key);
    this.refresh();
  }

  /** A key or dial went out of view (another page, folder or profile). */
  disappear(id) {
    this.keys.delete(id);
    if (this.keys.size === 0) this.stop();
  }

  /** A key's settings changed (in its property inspector). */
  settings(id, settings) {
    const key = this.keys.get(id);
    if (!key) return;
    const before = key.kind === 'value' ? key.settings.sensor : null;
    key.settings = settings || {};
    this.draw(key);
    // A value key showing another value: read it now.
    if (key.kind === 'value' && key.settings.sensor !== before) this.refresh();
  }

  /** A key was pressed (or a dial's touch strip tapped). */
  async press(id) {
    const key = this.keys.get(id);
    if (!key) return;
    const body = pressAction(key.kind, key.settings);
    // A value key: read the value again.
    if (!body) return this.refresh();
    await this.send(key, body);
  }

  /** A dial was pressed: lighting on or off. */
  async dialPress(id) {
    const key = this.keys.get(id);
    if (key) await this.send(key, { action: 'lighting_toggle' });
  }

  /**
   * A dial turned `ticks` steps (negative: down). Turning fast sends one request
   * at a time: each step counts from the brightness asked for last, and only the
   * latest is sent once the one running is done.
   */
  async rotate(id, ticks) {
    const key = this.keys.get(id);
    if (!key) return;
    if (!this.view) {
      await key.action.showAlert?.();
      return;
    }
    const dial = this.dial;
    const body = dialAction(dial.target ?? this.view.brightness, ticks);
    if (!body) return;
    dial.target = body.action === 'lighting_off' ? 0 : body.value;
    dial.next = body;
    if (dial.busy) return;
    dial.busy = true;
    try {
      while (dial.next) {
        const b = dial.next;
        dial.next = null;
        await this.send(key, b);
      }
    } finally {
      dial.busy = false;
      dial.target = null;
    }
  }

  /** Does `body` (`POST /api/quick`), after those sent before it, and shows the
   * answer on every key. */
  send(key, body) {
    const run = async () => {
      this.changes += 1;
      try {
        const view = await this.candela.call('POST', '/api/quick', body);
        // The answer has no sensor values: keep the last ones.
        this.view = { ...view, sensors: this.view?.sensors };
        this.drawAll();
      } catch (e) {
        this.log(`${body.action}: ${e?.message || e}`);
        await key.action.showAlert?.();
        this.refresh();
      } finally {
        this.changes += 1;
      }
    };
    this.queue = this.queue.then(run);
    return this.queue;
  }

  /**
   * Reads Candela's state now and redraws; then again after a while, as long
   * as a key is in view. Calls while a read runs share it (and read once more
   * after it, so a new value key gets its value).
   */
  refresh() {
    if (this.reading) {
      this.again = true;
      return this.reading;
    }
    clearTimeout(this.timer ?? undefined);
    this.timer = null;
    if (this.keys.size === 0) return Promise.resolve();
    this.reading = this.read().finally(() => {
      this.reading = null;
      if (this.again) {
        this.again = false;
        this.refresh();
      } else {
        this.schedule();
      }
    });
    return this.reading;
  }

  async read() {
    const sensors = wantedSensors(this.keys.values());
    const query = sensors.length ? `?sensors=${encodeURIComponent(sensors.join(','))}` : '';
    const changes = this.changes;
    let view = null;
    try {
      view = await this.candela.call('GET', `/api/quick${query}`);
    } catch (e) {
      if (this.view) this.log(`Candela can't be reached: ${e?.message || e}`);
    }
    // A change ran meanwhile (the count is odd while one runs): this may be from
    // before it, and its answer has already been shown.
    if (changes % 2 === 1 || changes !== this.changes) return;
    this.view = view;
    this.drawAll();
  }

  schedule() {
    clearTimeout(this.timer ?? undefined);
    this.timer = this.keys.size === 0 ? null : setTimeout(() => this.refresh(), this.view ? this.pollMs : this.awayPollMs);
    // The connection to Stream Deck keeps the plugin running, not this.
    this.timer?.unref?.();
  }

  stop() {
    clearTimeout(this.timer ?? undefined);
    this.timer = null;
  }

  drawAll() {
    for (const key of this.keys.values()) this.draw(key);
  }

  /** Sends a key its picture (or a dial its touch strip) when it changed. */
  draw(key) {
    if (key.dial) {
      const feedback = dialFeedback(key.kind, this.view);
      const text = JSON.stringify(feedback);
      if (text === key.drawn) return;
      key.drawn = text;
      key.action.setFeedback?.(feedback)?.catch?.(() => {});
      return;
    }
    const url = svgUrl(keySvg(face(key.kind, key.settings, this.view)));
    if (url === key.drawn) return;
    key.drawn = url;
    key.action.setImage?.(url)?.catch?.(() => {});
  }

  /**
   * What a property inspector offers: the profiles, cooling profiles and values,
   * and whether Candela was found.
   * @param {{ problem?: string, target?: any }} [finder]
   */
  async choices(finder) {
    const out = { found: false, problem: '', profiles: [], cooling: [], sensors: [] };
    try {
      const [view, sensors] = await Promise.all([
        this.candela.call('GET', '/api/quick'),
        this.candela.call('GET', '/api/quick/sensors'),
      ]);
      out.found = true;
      out.profiles = Array.isArray(view?.profiles) ? view.profiles : [];
      out.cooling = Array.isArray(view?.cooling_profiles) ? view.cooling_profiles : [];
      out.sensors = Array.isArray(sensors?.sensors) ? sensors.sensors : [];
    } catch (e) {
      out.problem = finder?.problem || String(e?.message || e);
    }
    return out;
  }
}
