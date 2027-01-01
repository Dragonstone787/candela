// @ts-check
// A keyboard's Key test (`#/devices/<id>/keytest`; docs/develop/website.md, "The pages"), only on
// the PC Candela runs on: the keyboard drawn as the Keybinds page draws it
// (keyboard/board-pick.js; what it doesn't tell of itself the user says there or here),
// and the keys pressed light up on it, so that the owner sees the right key arrive and
// work. What it holds is lib/key-test.js; this shows it and takes the keys.
//
// Start, or a click on the drawing, gives the drawing the keyboard: every key is the
// test's, held back from the page and the browser as far as a page can, and Candela's
// own hotkeys rest meanwhile (`POST /api/hotkeys/pause`, renewed) so that one of them
// arrives too. Keys only the keyboard tells of come from the service
// (`POST /api/hotkeys/heard`) while the drawing has such a key. It ends with Stop, a
// click elsewhere, the focus or the window going away, and Esc held for a second; Tab
// onto the drawing starts nothing. Remember (kept in this browser) keeps the keys
// pressed marked; Start over clears them. The key pressed last and the count are said
// politely, once the keys rest.

import { CdElement } from '../../base/element.js';
import { html, nothing } from '../../base/lit.js';
import { api, storage } from '../../core.js';
import '../../kit/button.js';
import '../../kit/card.js';
import '../../kit/keymap.js';
import '../../kit/layout.js';
import '../../kit/status-chips.js';
import '../../kit/switch.js';
import { hotkeyService } from '../../lib/hotkey.js';
import { formatNumber, messages } from '../../lib/i18n.js';
import { KeyTest, arrives } from '../../lib/key-test.js';
import { boardPicker, drawnBoard, onDevices } from '../keyboard/board-pick.js';

/** @typedef {import('../keyboard/board-pick.js').Boards} Boards @typedef {import('../../lib/board.js').Board} Board */

const t = messages('devices.keytest', {
  heading: 'Keys',
  help: 'Start, then press the keys: each lights up as it arrives. Keys the keyboard handles itself (Fn, its light and profile keys, the power key) and what Windows keeps (Win+L) never reach the page, so they can’t show. To stop, hold Esc for a second or click elsewhere.',
  start: 'Start',
  stop: 'Stop',
  holdEsc: 'Hold Esc to stop',
  remember: 'Remember',
  startOver: 'Start over',
  values: 'Key test',
  pressed: 'Pressed',
  count: '{n} of {of}',
  last: 'Last',
  most: 'At once',
  loose: 'Not on the drawing',
  drawing: 'Key test of {name}',
  said: '{key}; {count} pressed',
});

/** Candela's hotkeys rest this long, renewed at half of it while the test runs. */
const PAUSE_S = 60;
/** A key with no letting go (Print Screen, a key the keyboard tells of) shows down this long. */
const FLASH_MS = 300;
/** Esc held this long ends the test. */
const ESC_MS = 1000;
/** The key pressed last is said once the keys rest this long. */
const SAY_MS = 700;
/** This browser's choice. */
const REMEMBER = 'devices.keyTestRemember';

export class CdKeyTest extends CdElement {
  static properties = {
    device: { attribute: false },
    boards: { state: true },
    running: { state: true },
    remember: { state: true },
    said: { state: true },
    turn: { state: true },
  };

  /** Ends what runs with the test: the hotkeys' rest and the wait for keys the keyboard tells of. @type {AbortController | null} */
  #run = null;
  #escTimer = 0;
  #sayTimer = 0;
  /** Keys shown down for a moment. @type {Set<string>} */
  #flashing = new Set();
  /** Keys whose letting go is still to come from before the test (Enter or Space on Start). @type {Set<string>} */
  #skip = new Set();
  /** The keyboard and the drawing the test is for, by its keys. */
  #drawn = '';

  constructor() {
    super();
    /** @type {any} */
    this.device = null;
    /** `GET /api/keyboards`. @type {Boards | null} */
    this.boards = null;
    this.running = false;
    this.remember = storage.get(REMEMBER, true) !== false;
    /** What the live region says. */
    this.said = '';
    /** Goes up with every key, so that the page draws again. */
    this.turn = 0;
    /** @type {Board | null} */
    this.board = null;
    /** @type {KeyTest | null} */
    this.test = null;
  }

  /** The keys that arrived without a place on the drawing: `{ id, code, name, own? }`, to be put on it later. */
  get loose() {
    return this.test?.loose ?? [];
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'key-test';
    const life = this.life;
    this.#load();
    onDevices(() => this.#load(), life);
    window.addEventListener('blur', () => this.stop(), { signal: life });
    document.addEventListener('visibilitychange', () => { if (document.hidden) this.stop(); }, { signal: life });
  }

  disconnectedCallback() {
    this.stop();
    clearTimeout(this.#sayTimer);
    super.disconnectedCallback();
  }

  async #load() {
    const boards = await api.get('/api/keyboards').catch(() => null);
    if (this.life.aborted) return;
    // Without an answer: a keyboard the user says, its keys named by their places.
    this.boards = Array.isArray(boards?.keyboards) ? boards : this.boards ?? { keys: {}, keyboards: [] };
  }

  /**
   * The drawing, and the test for it: a new drawing of the same keyboard (another size or
   * shape picked) keeps what was pressed of the keys it still has; another keyboard (the
   * page shows the next device in this element) starts afresh.
   * @param {Map<string, unknown>} changed
   */
  willUpdate(changed) {
    if (!this.boards || !this.device) return;
    const other = changed.has('device') && /** @type {any} */ (changed.get('device'))?.id !== this.device.id;
    if (other) this.stop();
    const board = drawnBoard(this.boards, this.device.id);
    const drawn = `${this.device.id}\n${board.keys.map((k) => `${k.id}:${k.label}`).join(' ')}`;
    if (drawn === this.#drawn && this.test) return;
    this.#drawn = drawn;
    this.board = board;
    const was = other ? null : this.test;
    this.test = new KeyTest(board, this.boards.keys);
    if (was) {
      for (const id of was.pressed) if (board.keys.some((k) => k.id === id)) this.test.pressed.add(id);
      this.test.loose = was.loose;
      this.test.last = was.last;
      this.test.most = was.most;
    }
  }

  /** @returns {HTMLElement | null} */
  get #area() {
    return this.querySelector('.kt-board');
  }

  /** Starts the test: the drawing has the keyboard. @param {boolean} [byKey]  Started with Enter or Space, whose letting go is no key. */
  start(byKey = false) {
    if (this.running || !this.test) return;
    this.running = true;
    this.#skip = new Set(byKey ? ['Enter', 'NumpadEnter', 'Space'] : []);
    const run = this.#run = new AbortController();
    this.#rest(PAUSE_S);
    const renew = setInterval(() => this.#rest(PAUSE_S), (PAUSE_S / 2) * 1000);
    run.signal.addEventListener('abort', () => clearInterval(renew), { once: true });
    if (this.test.hasOwn) this.#listen(run.signal);
    this.updateComplete.then(() => this.#area?.focus({ preventScroll: true }));
  }

  /** Ends it: what was down is let go, the hotkeys work again. @param {{ focus?: boolean }} [o]  The focus goes to Start. */
  stop({ focus = false } = {}) {
    if (!this.running) return;
    this.running = false;
    clearTimeout(this.#escTimer);
    this.#run?.abort();
    this.#run = null;
    this.#rest(0);
    this.test?.release();
    this.#flashing.clear();
    this.turn++;
    if (focus) this.updateComplete.then(() => /** @type {HTMLElement | null} */ (this.querySelector('.kt-start button'))?.focus());
  }

  /** @param {number} seconds  0 ends the rest. */
  #rest(seconds) {
    hotkeyService.pause(seconds).catch(() => {});
  }

  /** Takes the keys only the keyboard tells of, while the test runs. @param {AbortSignal} signal */
  async #listen(signal) {
    while (!signal.aborted) {
      const asked = performance.now();
      let key;
      try {
        ({ key } = await hotkeyService.heard(PAUSE_S, signal));
      } catch { return; }
      // No key after the whole wait: ask again; none at once is a service that doesn't wait.
      if (!key && performance.now() - asked < 1000) return;
      // (A button of another device, "Button5@3344-0194", is no key of this keyboard.)
      if (signal.aborted || !key || key.includes('@') || !this.test) continue;
      this.#flash(this.test.heard(key));
      this.#changed();
    }
  }

  /** Shows a key down for a moment. @param {string} id */
  #flash(id) {
    if (!id) return;
    this.#flashing.add(id);
    setTimeout(() => { this.#flashing.delete(id); this.turn++; }, FLASH_MS);
  }

  /** Draws again, and says the key pressed last once the keys rest. */
  #changed() {
    this.turn++;
    clearTimeout(this.#sayTimer);
    this.#sayTimer = window.setTimeout(() => {
      const test = this.test;
      if (test?.last) this.said = t('said', { key: lastText(test.last), count: this.#countText() });
    }, SAY_MS);
  }

  #countText() {
    const { pressed, of } = this.test?.count ?? { pressed: 0, of: 0 };
    return t('count', { n: formatNumber(pressed), of: formatNumber(of) });
  }

  /** @param {KeyboardEvent} e */
  #keydown(e) {
    if (!this.running || !this.test) return;
    e.preventDefault();
    e.stopPropagation();
    this.#skip.delete(e.code);
    if (e.key === 'Escape' && !e.repeat) {
      clearTimeout(this.#escTimer);
      this.#escTimer = window.setTimeout(() => this.stop({ focus: true }), ESC_MS);
    }
    if (this.test.keyDown(e)) this.#changed();
  }

  /** @param {KeyboardEvent} e */
  #keyup(e) {
    if (!this.running || !this.test) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === 'Escape') clearTimeout(this.#escTimer);
    if (this.#skip.delete(e.code) && !this.test.down.has(e.code)) return;
    this.#flash(this.test.keyUp(e));
    this.#changed();
  }

  /** @param {MouseEvent} e */
  #toggle(e) {
    if (this.running) this.stop();
    else this.start(e.detail === 0);
  }

  /** @param {Event} e */
  #remember(e) {
    this.remember = /** @type {any} */ (e.currentTarget).checked;
    storage.set(REMEMBER, this.remember);
  }

  #startOver() {
    this.test?.clear();
    this.said = '';
    this.turn++;
  }

  /** How each key of the drawing looks: down now, pressed before (with Remember), faint when it can never arrive, or as it is. */
  #marks() {
    const test = this.test;
    /** @type {Record<string, import('../../kit/keymap.js').Mark>} */
    const marks = {};
    if (!test) return marks;
    for (const k of test.board.keys) if (!arrives(k)) marks[k.id] = { tone: 'faint' };
    for (const id of test.pressed) if (this.remember) marks[id] = { tone: 'was', icon: 'check' };
    for (const id of [...test.down, ...this.#flashing]) marks[id] = { tone: 'down' };
    return marks;
  }

  render() {
    const d = this.device;
    const test = this.test;
    if (!d || !this.boards || !this.board || !test) return nothing;
    const last = test.last;
    const chips = [
      { key: 'pressed', label: t('pressed'), value: this.#countText() },
      { key: 'last', label: t('last'), value: last ? lastText(last) : '–' },
      { key: 'most', label: t('most'), value: formatNumber(test.most) },
    ];
    return html`<cd-card heading=${t('heading')} help=${t('help')}>
      <div class="kt">
        <cd-toolbar note=${this.running ? t('holdEsc') : ''}>
          <cd-button class="kt-start" small ?primary=${!this.running} icon=${this.running ? 'stop' : 'play'} label=${this.running ? t('stop') : t('start')}
            @pointerdown=${(/** @type {Event} */ e) => e.preventDefault()} @click=${(/** @type {MouseEvent} */ e) => this.#toggle(e)}></cd-button>
          <cd-switch label=${t('remember')} .checked=${this.remember} @change=${(/** @type {Event} */ e) => this.#remember(e)}></cd-switch>
          ${test.any ? html`<cd-button small ghost icon="reset" label=${t('startOver')} @click=${() => this.#startOver()}></cd-button>` : nothing}
          <div class="kt-pick" end>${boardPicker(this.boards, () => this.requestUpdate(), d.id)}</div>
        </cd-toolbar>
        <cd-status-chips class="kt-values" label=${t('values')} .chips=${chips}></cd-status-chips>
        <div class="kt-board" role="application" tabindex=${this.running ? '0' : '-1'} aria-label=${t('drawing', { name: d.name })}
          aria-describedby="kt-how" ?data-running=${this.running}
          @click=${() => this.start()} @keydown=${(/** @type {KeyboardEvent} */ e) => this.#keydown(e)}
          @keyup=${(/** @type {KeyboardEvent} */ e) => this.#keyup(e)} @blur=${() => this.stop()}
          @contextmenu=${(/** @type {Event} */ e) => { if (this.running) e.preventDefault(); }}>
          <cd-keymap shows .board=${this.board} .marks=${this.#marks()}></cd-keymap>
        </div>
        <span class="vh" id="kt-how">${t('holdEsc')}</span>
        ${test.loose.length ? html`<div class="kt-loose" data-part="loose">
          <span class="kt-caption">${t('loose')}</span>
          <cd-status-chips label=${t('loose')} .chips=${test.loose.map((l) => ({ key: l.id, label: l.name }))}></cd-status-chips>
        </div>` : nothing}
        <p class="vh" aria-live="polite" data-part="said">${this.said}</p>
      </div>
    </cd-card>`;
  }
}
customElements.define('cd-key-test', CdKeyTest);

/** The key pressed last in words: what it is called, and its place where that says more ("Z · KeyY"). @param {import('../../lib/key-test.js').Last} last */
function lastText({ name, code }) {
  return code && code !== name ? `${name} · ${code}` : name;
}
