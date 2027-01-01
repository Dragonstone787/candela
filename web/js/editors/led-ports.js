// @ts-check
// <cd-led-ports>: what hangs on each plain LED port of a controller (a `led_channels`
// setup; docs/develop/api/device-setup.md, "Parts for a plain LED port"): the chain of every port drawn
// in wiring order, with the LEDs it uses of those it takes. A click on a part
// chooses it: how many, turned, mirrored, its place (dragging moves it too), its LED
// count where it can have several, the fan header that spins it. Add opens the
// picker beside it (part-picker.js).
//
// - `device`: the device; `zones`: its zones as they are now (they change with every
//   save), for lighting the parts.
// - `detect`: the button "Detect connected devices", which stands at the top.
// - `changed` (an event): the device has a new setup. `ports`: the ports were read;
//   `portNames` are their names (none until then).
// - reload(): what the service has now, unless something here isn't saved yet.
//
// A change is saved half a second after the last one, as it is; one the port or the
// controller can't take stays here, says why and isn't sent. A port whose size the
// controller reports itself keeps it: its parts say what its LEDs are, and those they
// leave stay a plain run at the end.

import { CdElement, icon } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { api, reportError } from '../core.js';
import { loadFans, putSetup } from '../data.js';
import { highlight } from '../drawings.js';
import { EDGE_COLORS } from '../lib/color.js';
import { editHistory } from '../lib/edit-history.js';
import * as P from '../lib/led-parts.js';
import { formatNumber } from '../lib/i18n.js';
import { zoneName } from '../lib/reading-names.js';
import { debounce, enc, isObj } from '../lib/util.js';
import { note, saveStateText } from '../ui.js';
import { actions, isTextField, menuItems } from '../kit/menu.js';
import { toast } from '../kit/toast.js';
import '../kit/button.js';
import '../kit/help.js';
import '../kit/number.js';
import '../kit/segmented.js';
import '../kit/switch.js';
import { partArt } from './part-art.js';
import { bar } from './part-picker.js';
import { adapterText, nameOf, openText, partHelp, t, withCount, wrongText } from './port-words.js';
import { setupWarning } from '../lib/device-words.js';

/** @typedef {import('../lib/led-parts.js').Entry} Entry */
/** @typedef {import('../lib/led-parts.js').Port} Port */
/** @typedef {import('../lib/led-parts.js').Channel} Channel */
/** @typedef {import('../lib/led-parts.js').Shown} Shown */

const SAVE_MS = 500;
const CHECK_MS = 8000;
/** A part's height in the chain; smaller once a port has many. */
const TALL = 64;
const SMALL = 48;
const MANY = 8;
/** A strip is this wide for each of its millimetres, within these bounds. */
const STRIP = { scale: 0.32, least: 64, most: 190 };
/** The pointer moves this far before a press becomes a drag. */
const DRAG_PX = 6;

export class CdLedPorts extends CdElement {
  static properties = {
    device: { attribute: false },
    zones: { attribute: false },
    detect: { attribute: false },
    ports: { state: true },
    channels: { state: true },
    error: { state: true },
    refused: { state: true },
    warnings: { state: true },
    fans: { state: true },
    chosen: { state: true },
    adding: { state: true },
    drag: { state: true },
  };

  /** @type {ReturnType<typeof editHistory<null>>} */
  #history = editHistory();
  #save = debounce(() => { this.#send(); }, SAVE_MS);
  /** The save under way. @type {Promise<void>} */
  #saving = Promise.resolve();
  /** Counts the edits: an answer older than the last one doesn't replace it. */
  #edits = 0;
  #saved = 0;
  /** A drag just ended: the click that comes with it chooses nothing. */
  #dragged = false;

  constructor() {
    super();
    /** @type {any} */
    this.device = null;
    /** @type {any[]} */
    this.zones = [];
    /** @type {HTMLElement | null} */
    this.detect = null;
    /** `GET …/ports`, once read. @type {any} */
    this.ports = null;
    /** @type {import('../lib/led-parts.js').Catalogue | null} */
    this.cat = null;
    /** @type {any[]} */
    this.layouts = [];
    /** @type {Channel[]} */
    this.channels = [];
    this.error = '';
    /** Why the service didn't take the last save. */
    this.refused = '';
    /** @type {string[]} */
    this.warnings = [];
    /** The fan headers a part can be noted on. @type {{ value: string, label: string }[]} */
    this.fans = [];
    /** The chosen entry of each port. @type {Record<number, number>} */
    this.chosen = {};
    /** What the picker is open for. @type {{ port: number, edit: number | null } | null} */
    this.adding = null;
    /** @type {{ port: number, from: number, to: number } | null} */
    this.drag = null;
  }

  connectedCallback() {
    super.connectedCallback();
    this.addEventListener('keydown', (e) => this.#key(e), { signal: this.life });
    this.#load(true);
    loadFans().then((f) => {
      const list = Array.isArray(f?.channels) ? f.channels : [];
      this.fans = list.filter((/** @type {any} */ c) => c?.device && c.channel != null).map((/** @type {any} */ c) => ({
        value: `${c.device}/${c.channel}`,
        label: [c.device_name, c.label || c.name || c.channel].filter(Boolean).join(' · '),
      }));
    }).catch(() => {});
  }

  disconnectedCallback() {
    // The last change is sent, however the page is left.
    this.#save.flush();
    super.disconnectedCallback();
  }

  /* ─── Reading and saving ─── */

  get #url() { return `/api/devices/${enc(this.device.id)}`; }

  reload() {
    if (this.#edits === this.#saved) this.#load();
  }

  /** @param {boolean} [first]  With the list of parts. */
  async #load(first = false) {
    const edits = this.#edits;
    try {
      const [setup, ports, parts] = await Promise.all([
        api.get(`${this.#url}/setup`), api.get(`${this.#url}/ports`), first || !this.cat ? api.get('/api/parts') : null,
      ]);
      if (parts) this.cat = P.catalogue(parts);
      this.layouts = Array.isArray(setup?.limits?.layouts) ? setup.limits.layouts : [];
      this.warnings = Array.isArray(setup?.warnings) ? setup.warnings.map(String) : [];
      this.error = '';
      const list = P.channelsOf(setup?.value, ports.ports);
      this.ports = ports;
      this.dispatchEvent(new Event('ports'));
      // Edited meanwhile, or as it is here: the steps to undo stay.
      if (edits !== this.#edits || (this.#history.depth && P.sameChannels(list, this.channels))) return;
      this.channels = list;
      this.#history.reset(JSON.stringify(list), null);
    } catch (e) {
      if (!this.ports) this.error = /** @type {Error} */ (e).message;
    }
  }

  /** How far over the controller's own limit all ports together are, 0 when they fit. */
  get #over() { return Math.max(0, this.ports.total_leds == null ? 0 : this.#all() - this.ports.total_leds); }

  /** Whether the setup can't be saved as it is: its port, or the line at the top, says why. */
  get #unfit() {
    return this.#over > 0 || this.#ports.some((p) => P.wrong(p, { used: this.#used(p.port), entries: this.#list(p.port).length, maxEntries: this.cat?.maxEntries }));
  }

  /** @param {'' | 'pending' | 'saving' | 'saved' | 'error'} state */
  #say(state) {
    const el = this.querySelector('.save-state');
    if (el) saveStateText(el, state);
  }

  #send() {
    this.#saving = this.#saving.then(async () => {
      if (this.#unfit) { this.#say('error'); return; }
      const edits = this.#edits;
      this.#say('saving');
      try {
        const res = await putSetup(this.device.id, { channels: this.channels });
        if (Array.isArray(res?.zones)) this.zones = res.zones;
        this.refused = '';
        this.#saved = edits;
        if (edits === this.#edits) this.#say('saved');
        this.dispatchEvent(new Event('changed'));
        const fresh = await api.get(`${this.#url}/setup`).catch(() => null);
        if (isObj(fresh)) this.warnings = Array.isArray(fresh.warnings) ? fresh.warnings.map(String) : [];
      } catch (e) {
        this.refused = /** @type {Error} */ (e).message;
        this.#say('error');
      }
    });
  }

  /** Every change: shown at once, a step to undo, saved a moment later. @param {Channel[]} channels */
  #show(channels) {
    this.channels = channels;
    this.#edits++;
    this.refused = '';
    this.#say('pending');
    this.#save();
  }

  /** A port's new list. @param {number} port @param {Entry[]} list @param {number} [chosen] */
  #set(port, list, chosen) {
    this.#show(this.channels.map((c, i) => (i === port ? { ...c, devices: list } : c)));
    this.#history.record(JSON.stringify(this.channels), null);
    if (chosen != null) this.chosen = { ...this.chosen, [port]: chosen };
  }

  /** @param {'undo' | 'redo'} way */
  #step(way) {
    const step = this.#history[way]();
    if (step) this.#show(JSON.parse(step.state));
  }

  /** @param {KeyboardEvent} e */
  #key(e) {
    if (e.key === 'Escape' && this.drag) {
      e.preventDefault();
      this.drag = null;
      return;
    }
    if (!(e.ctrlKey || e.metaKey) || e.altKey || !(e.target instanceof Element) || isTextField(e.target)) return;
    const k = e.key.toLowerCase();
    if (k !== 'z' && k !== 'y') return;
    e.preventDefault();
    this.#step(k === 'y' || e.shiftKey ? 'redo' : 'undo');
  }

  /* ─── What is on the ports ─── */

  /** @returns {string[]} */
  get portNames() { return this.#ports.map((p) => p.name); }

  /** @returns {Port[]} */
  get #ports() { return this.ports?.ports ?? []; }

  /** @param {number} port */
  #list(port) { return this.channels[port]?.devices ?? []; }

  /** @param {Entry} e */
  #shown(e) { return P.describe(e, /** @type {any} */ (this.cat), this.layouts); }

  /** @param {number} port */
  #used(port) { return P.listLeds(this.#list(port), /** @type {any} */ (this.cat), this.layouts); }

  /** The LEDs of all ports together: a fixed one always has all of its own. */
  #all() { return this.#ports.reduce((n, p) => n + (p.fixed ? p.max_leds : this.#used(p.port)), 0); }

  /** The chosen entry's place on a port; the first one until another is. @param {number} port */
  #at(port) {
    const n = this.#list(port).length;
    return Math.min(this.chosen[port] ?? 0, n - 1);
  }

  /** @param {number} port @param {number} i @param {Partial<Entry>} change */
  #change(port, i, change) { this.#set(port, P.changed(this.#list(port), i, change)); }

  /** @param {number} port @param {number} from @param {number} to */
  #move(port, from, to) { this.#history.cut(); this.#set(port, P.moved(this.#list(port), from, to), to); }

  /** @param {number} port @param {number} i */
  #remove(port, i) {
    const list = this.#list(port);
    const name = withCount(list[i], this.#shown(list[i]));
    this.#history.cut();
    this.#set(port, list.filter((_, k) => k !== i), Math.max(0, i - 1));
    this.#undoToast(t('removed', { name }));
    this.updateComplete.then(() => {
      const box = this.querySelector(`.lp-port[data-port="${port}"]`);
      /** @type {HTMLElement | null} */ (box?.querySelector('.lp-group[aria-pressed="true"]') ?? box?.querySelector('.lp-add'))?.focus({ preventScroll: true });
    });
  }

  /** @param {string} text */
  #undoToast(text) {
    const at = this.#edits;
    toast(text, { timeout: 6000, undo: () => { if (this.isConnected && at === this.#edits) this.#step('undo'); } });
  }

  /** @param {number} port @param {Entry} e */
  #picked(port, e) {
    const edit = this.adding?.edit;
    this.#history.cut();
    if (edit != null) {
      this.#change(port, edit, e);
      this.adding = null;
      return;
    }
    const list = P.withEntry(this.#list(port), e, this.cat?.maxCount ?? 12);
    this.#set(port, list, list.length - 1);
    this.#undoToast(t('added', { name: withCount(e, this.#shown(e)) }));
    this.updateComplete.then(() => {
      const chain = this.querySelector(`.lp-port[data-port="${port}"] .lp-chain`);
      if (chain) chain.scrollLeft = chain.scrollWidth;
    });
  }

  /** @param {number} port @param {number | null} [edit]  The entry to edit. */
  #open(port, edit = null) {
    this.adding = { port, edit };
  }

  /** @returns {import('./part-picker.js').PickerFor | null} */
  get #to() {
    const a = this.adding;
    const port = a && this.#ports[a.port];
    if (!a || !port) return null;
    const list = this.#list(a.port);
    const edit = a.edit == null ? null : list[a.edit] ?? null;
    const own = edit ? P.entryLeds(edit, /** @type {any} */ (this.cat), this.layouts) : 0;
    const used = this.#used(a.port) - own;
    const url = `${this.#url}/ports/${port.port}/count`;
    return {
      port, edit, used, plug: this.ports.plug, adapters: this.ports.adapters,
      entries: list.length - (edit ? 1 : 0), all: this.#all() - own,
      // A port of a set size takes no more of the total, whatever is named on it.
      total: port.fixed ? null : this.ports.total_leds ?? null,
      before: a.edit == null ? used : P.listLeds(list.slice(0, a.edit), /** @type {any} */ (this.cat), this.layouts),
      light: async (leds) => {
        // A save would end the light: the last one goes first.
        this.#save.flush();
        await this.#saving;
        return api.post(url, { leds });
      },
      dark: () => api('DELETE', url),
      darkNow: () => { fetch(url, { method: 'DELETE', keepalive: true }).catch(() => {}); },
    };
  }

  /** Lights each part in its colour, its first LED white, for a few seconds. */
  async #check() {
    this.#save.flush();
    await this.#saving;
    const ranges = P.checkRanges({
      names: this.#ports.map((p) => p.name), channels: this.channels, zones: this.zones, colors: EDGE_COLORS, leds: (e) => this.#shown(e),
    });
    if (!ranges.length) { toast(t('nothingToCheck')); return; }
    try {
      await highlight(this.device.id, { ranges, fill: '#000000', ms: CHECK_MS });
      toast(t('checking'), { timeout: 4000 });
    } catch (e) { reportError(e, t('checkFailed')); }
  }

  /* ─── Dragging a part along the chain ─── */

  /** @param {PointerEvent} e @param {number} port @param {number} from */
  #press(e, port, from) {
    // A finger scrolls the chain; the arrows move the part there.
    this.#dragged = false;
    if (e.button !== 0 || e.pointerType === 'touch' || this.#list(port).length < 2) return;
    const group = /** @type {HTMLElement} */ (e.currentTarget);
    const chain = /** @type {HTMLElement} */ (group.parentElement);
    const x0 = e.clientX;
    const done = new AbortController();
    const opts = { signal: done.signal };
    window.addEventListener('pointermove', (m) => {
      if (!this.#dragged && Math.abs(m.clientX - x0) < DRAG_PX) return;
      if (this.#dragged && !this.drag) return;
      this.#dragged = true;
      const mids = [...chain.querySelectorAll('button.lp-group')].map((g) => { const r = g.getBoundingClientRect(); return r.left + r.width / 2; });
      const before = mids.filter((mid, i) => i !== from && mid < m.clientX).length;
      if (this.drag?.to !== before) this.drag = { port, from, to: before };
    }, opts);
    const end = (/** @type {boolean} */ drop) => {
      done.abort();
      const d = this.drag;
      this.drag = null;
      if (drop && d && d.to !== d.from) this.#move(port, d.from, d.to);
      // The click of this press comes next, in this task.
      setTimeout(() => { this.#dragged = false; });
    };
    window.addEventListener('pointerup', () => end(true), opts);
    window.addEventListener('pointercancel', () => end(false), opts);
    window.addEventListener('keydown', (k) => { if (k.key === 'Escape') this.drag = null; }, opts);
    this.life.addEventListener('abort', () => done.abort(), { once: true, signal: done.signal });
  }

  /* ─── Drawing it ─── */

  render() {
    const total = this.ports?.total_leds;
    const over = this.ports && this.cat ? this.#over : 0;
    return html`<section class="lp" aria-label=${t('title')}>
      <div class="lp-top"><h3>${t('title')}</h3><cd-help label=${t('about')} .text=${[t('help'), t('helpFirst')]}></cd-help>
        ${total != null ? html`<span class="lp-all">${t('allPorts')}${this.#meter(this.#all(), total)}</span>` : nothing}
        ${over ? this.#unsaved(wrongText({ why: 'total', n: over })) : nothing}
        <span class="lp-grow"></span><span class="save-state" role="status"></span>
        ${this.ports ? html`<cd-button small ghost icon-only icon="undo" label=${t('undo')} ?disabled=${!this.#history.canUndo} @click=${() => this.#step('undo')}></cd-button>
          <cd-button small ghost icon-only icon="redo" label=${t('redo')} ?disabled=${!this.#history.canRedo} @click=${() => this.#step('redo')}></cd-button>
          <cd-button small icon="identify" label=${t('check')} title=${t('checkTitle')} ?disabled=${!this.device.enabled} @click=${() => this.#check()}></cd-button>` : nothing}
        ${this.detect}</div>
      ${this.error ? html`<div class="lp-failed" role="alert"><span>${t('loadFailed', { why: this.error })}</span><cd-button small label=${t('tryAgain')} @click=${() => this.#load(true)}></cd-button></div>` : nothing}
      ${this.refused ? html`<div class="lp-note" role="alert">${icon('warn')}<span><strong>${t('notApplied')}</strong> ${this.refused}</span></div>` : nothing}
      ${this.warnings.map((w) => note(setupWarning(w), 'warn'))}
      ${this.ports && this.cat ? this.#ports.map((p) => this.#port(p)) : nothing}
      <cd-part-picker .to=${this.#to} .cat=${this.cat}
        @pick=${(/** @type {CustomEvent} */ e) => this.#picked(/** @type {any} */ (this.adding).port, e.detail)} @close=${() => { this.adding = null; }}></cd-part-picker>
    </section>`;
  }

  /** What doesn't fit, where it doesn't. @param {string} why */
  #unsaved(why) { return html`<span class="lp-over" role="alert">${icon('warn')}${t('notSaved', { why })}</span>`; }

  /** @param {number} used @param {number} max */
  #meter(used, max) {
    return html`<span class=${`lp-meter${used > max ? ' over' : ''}`}><span class="tnum">${t('used', { n: used, max })}</span>${bar(used, 0, max)}</span>`;
  }

  /** @param {Port} p */
  #port(p) {
    const list = this.#list(p.port);
    const used = this.#used(p.port);
    const w = P.wrong(p, { used, entries: list.length, maxEntries: this.cat?.maxEntries });
    const open = this.adding?.port === p.port;
    const most = /** @type {any} */ (this.cat).maxEntries;
    const full = list.length >= most;
    // What the parts leave of a port that always has all its LEDs.
    const rest = p.fixed ? Math.max(0, p.max_leds - used) : 0;
    return html`<section class=${`lp-port${open ? ' open' : ''}`} data-port=${p.port} aria-label=${zoneName(p.name)}>
      <header><h4 title=${zoneName(p.name)}>${zoneName(p.name)}</h4><span class="lp-grow"></span>
        ${w ? this.#unsaved(wrongText(w)) : nothing}
        ${p.fixed ? html`<span class="lp-fixed"><span class="lp-sub">${t('fixed')}</span><cd-help label=${t('fixedAbout', { port: zoneName(p.name) })} text=${t('fixedHelp')}></cd-help></span>` : nothing}
        ${p.fixed && !list.length ? html`<span class="lp-meter"><span class="tnum">${t('leds', { n: p.max_leds })}</span></span>` : this.#meter(used, p.max_leds)}
        <cd-button class="lp-add" small icon="plus" label=${t('add')} full-label=${`${t('add')}: ${zoneName(p.name)}`} ?disabled=${full || !p.max_leds}
          title=${full ? t('full', { n: most }) : ''} @click=${() => this.#open(p.port)}></cd-button></header>
      ${list.length || rest ? html`${this.#chain(p, list, rest)}${list.length ? this.#edit(p, list) : nothing}` : html`<p class="lp-empty">${t('empty')}</p>`}
      ${this.#amps(p, p.fixed ? p.max_leds : used)}
    </section>`;
  }

  /**
   * The current port `p` would give its `leds` LEDs in full white, against its
   * rating where the maker names one; amber when over it, with the switch that keeps
   * the port within it. Nothing for a port without LEDs.
   * @param {Port} p @param {number} leds
   */
  #amps(p, leds) {
    const rated = Number(p.rated_ma) > 0 ? Number(p.rated_ma) : null;
    const keep = !!this.channels[p.port]?.keep_within;
    if (!leds && !keep) return nothing;
    const a = formatNumber(P.whiteAmps(leds), { minimumFractionDigits: 1, maximumFractionDigits: 1 });
    const max = rated == null ? '' : formatNumber(rated / 1000, { maximumFractionDigits: 1 });
    const over = rated != null && P.whiteAmps(leds) * 1000 > rated;
    return html`<div class=${`lp-amps${over ? ' over' : ''}`}>
      ${over ? icon('warn') : nothing}<span class="tnum">${rated == null ? t('amps', { a }) : t('ampsOf', { a, max })}</span>
      <cd-help label=${t('ampsAbout', { port: zoneName(p.name) })} text=${t('ampsHelp')}></cd-help>
      ${rated != null ? html`<span class="lp-grow"></span><cd-switch label=${t('keep', { max })} .checked=${keep}
        @change=${(/** @type {any} */ e) => this.#keep(p.port, e.target.checked)}></cd-switch>` : nothing}
    </div>`;
  }

  /** Port `port` kept within its rating, or not. @param {number} port @param {boolean} on */
  #keep(port, on) {
    this.#history.cut();
    this.#show(this.channels.map((c, i) => {
      if (i !== port) return c;
      const { keep_within: _, ...rest } = c;
      return on ? { ...rest, keep_within: true } : rest;
    }));
    this.#history.record(JSON.stringify(this.channels), null);
  }

  /** @param {Port} p @param {Entry[]} list @param {number} rest  The LEDs after them that are the controller's own run. */
  #chain(p, list, rest) {
    const at = this.#at(p.port);
    const tall = list.reduce((n, e) => n + this.#shown(e).count, 0) > MANY ? SMALL : TALL;
    const drag = this.drag?.port === p.port ? this.drag : null;
    return html`<div class="lp-chain" role="group" aria-label=${t('chain', { port: zoneName(p.name) })} tabindex="-1"><span class="lp-plug" aria-hidden="true"></span>
      ${list.map((e, i) => {
        const s = this.#shown(e);
        const name = withCount(e, s);
        const pics = Array.from({ length: s.count }, () => partArt(s.look, { max: this.#room(s, e, tall), turn: e.turn, mirror: e.mirror }));
        // Where the dragged part would go: before this one, or after the last.
        const end = list.length - 1;
        const mark = !drag ? '' : i === drag.from ? ' from' : drag.to === i - (i > drag.from ? 1 : 0) ? ' before'
          : drag.to === end && i === (drag.from === end ? end - 1 : end) ? ' after' : '';
        return html`<button type="button" class=${`lp-group${mark}`} aria-pressed=${String(i === at)} aria-label=${name} title=${name} draggable="false"
          @pointerdown=${(/** @type {PointerEvent} */ ev) => this.#press(ev, p.port, i)}
          @click=${() => { if (!this.#dragged) this.chosen = { ...this.chosen, [p.port]: i }; }}
          ${actions({ name, items: () => this.#menu(p, i) })}>${pics}</button>`;
      })}${rest ? this.#rest(rest, !list.length, tall) : nothing}</div>`;
  }

  /** @param {number} n @param {boolean} all  It is the whole port. @param {number} tall */
  #rest(n, all, tall) {
    const run = { leds: n };
    const s = this.#shown(run);
    const name = t(all ? 'leds' : 'rest', { n });
    return html`<span class="lp-group" title=${name} role="img" aria-label=${name}>${partArt(s.look, { max: this.#room(s, run, tall), first: all })}</span>`;
  }

  /** The room one drawing has. @param {Shown} s @param {Entry} e @param {number} tall @returns {[number, number]} */
  #room(s, e, tall) {
    if (s.look.kind === 'fan') return [tall * 4, tall];
    const long = Math.min(STRIP.most, Math.max(STRIP.least, s.look.box[0] * STRIP.scale));
    return (e.turn ?? 0) % 180 ? [tall, Math.min(tall + 8, long)] : [s.look.box[0] / s.look.box[1] < 2 ? tall : long, tall];
  }

  /** What can be done with entry `i` of a port. @param {Port} p @param {number} i @returns {import('../kit/menu.js').MenuItem[]} */
  #menu(p, i) {
    const list = this.#list(p.port);
    const e = list[i];
    if (!e) return [];
    const fans = [...this.fans];
    if (e.fan && !fans.some((f) => f.value === e.fan)) fans.push({ value: e.fan, label: e.fan });
    return [
      ...(e.component === P.UNIVERSAL ? [{ label: t('edit'), icon: 'edit', run: () => this.#open(p.port, i) }] : []),
      { label: t('turn'), icon: 'refresh', run: () => this.#change(p.port, i, P.turnedOn(e)) },
      { label: t('mirror'), icon: 'mirror', checked: !!e.mirror, run: () => this.#change(p.port, i, P.mirroredOn(e)) },
      { separator: /** @type {const} */ (true) },
      { label: t('nearer'), icon: 'back', disabled: i === 0, run: () => this.#move(p.port, i, i - 1) },
      { label: t('further'), icon: 'chev', disabled: i === list.length - 1, run: () => this.#move(p.port, i, i + 1) },
      { separator: /** @type {const} */ (true) },
      { label: t('remove'), icon: 'x', run: () => this.#remove(p.port, i) },
      ...(e.component != null && fans.length ? [
        { group: t('fan') },
        ...[{ value: '', label: t('noFan') }, ...fans].map((f) => ({ label: f.label, radio: true, checked: (e.fan ?? '') === f.value, run: () => this.#change(p.port, i, { fan: f.value || undefined }) })),
      ] : []),
    ];
  }

  /** The chosen part's line. @param {Port} p @param {Entry[]} list */
  #edit(p, list) {
    const i = this.#at(p.port);
    const e = list[i];
    const s = this.#shown(e);
    const name = nameOf(e, s);
    const open = openText(s.part);
    const help = partHelp(s.part);
    const sub = [
      s.count > 1 ? t('each', { count: s.count, n: s.leds }) : t('leds', { n: s.leds }),
      s.what === 'gone' && !this.layouts.some((l) => l?.id === e.component) ? t('gone') : '',
      adapterText(s.part?.plug, this.ports.plug, this.ports.adapters),
      e.fan ? this.fans.find((f) => f.value === e.fan)?.label ?? e.fan : '',
    ].filter(Boolean).join(' · ');
    const btn = (/** @type {string} */ ic, /** @type {string} */ label, /** @type {() => void} */ run, disabled = false, /** @type {boolean | null} */ on = null) => html`<button type="button" class="icon-btn sm"
      aria-label=${label} title=${label} aria-pressed=${on == null ? nothing : String(on)} ?disabled=${disabled} @click=${run}>${icon(ic, ic === 'chev' && label === t('nearer') ? 'flip' : '')}</button>`;
    // On a narrow port these have a line of their own: it is there for every part of the chain, or for none.
    const line = list.some((x) => { const y = this.#shown(x); return y.counts.length > 1 || openText(y.part) || partHelp(y.part).length; });
    return html`<div class=${`lp-edit${line ? ' two' : ''}`}>
      <div class="lp-what"><span class="lp-name" title=${name}>${name}</span><span class="lp-sub" title=${sub}>${sub}</span></div>
      <div class="lp-open">${open ? html`<span class="lp-sub">${open}</span>` : nothing}${help.length ? html`<cd-help label=${t('aboutPart', { name })} .text=${help}></cd-help>` : nothing}
        ${s.counts.length > 1 ? html`<cd-segmented small hide-label label=${t('ledsOf', { name })} .value=${String(s.leds)} .options=${s.counts.map((n) => ({ value: String(n), label: String(n), title: t('leds', { n }) }))}
          @change=${(/** @type {any} */ ev) => this.#change(p.port, i, { leds: Number(ev.target.value) })}></cd-segmented>` : nothing}</div>
      ${s.what === 'run' ? html`<cd-number class="lp-count" hide-label label=${t('ledsOf', { name })} min="1" max=${p.max_leds} .value=${s.leds}
          @input=${(/** @type {any} */ ev) => this.#change(p.port, i, { leds: ev.target.value })}></cd-number>`
    : html`<cd-number class="lp-count" hide-label label=${t('howMany', { name })} min="1" max=${/** @type {any} */ (this.cat).maxCount} .value=${s.count}
          @input=${(/** @type {any} */ ev) => this.#change(p.port, i, { count: ev.target.value })}></cd-number>`}
      <div class="lp-acts">
        ${btn('refresh', t('turn'), () => this.#change(p.port, i, P.turnedOn(e)))}
        ${btn('mirror', t('mirror'), () => this.#change(p.port, i, P.mirroredOn(e)), false, !!e.mirror)}
        ${btn('chev', t('nearer'), () => this.#move(p.port, i, i - 1), i === 0)}
        ${btn('chev', t('further'), () => this.#move(p.port, i, i + 1), i === list.length - 1)}
        ${btn('x', t('remove'), () => this.#remove(p.port, i))}
      </div>
      <cd-menu class="lp-more" label=${t('more', { name })} placement="bottom-end" .items=${menuItems({ name, items: () => this.#menu(p, i) })}><cd-button small ghost icon-only icon="more" label=${t('more', { name })}></cd-button></cd-menu>
    </div>`;
  }
}
customElements.define('cd-led-ports', CdLedPorts);
