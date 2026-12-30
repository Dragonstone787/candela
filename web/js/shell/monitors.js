// @ts-check
// The monitors' own brightness, in the Now block (shell/now.js): a slider for
// each monitor, and one for all where there are several. The service asks the
// monitors over their cables (`/api/displays/brightness`), which can take
// seconds and wakes some of them up: so they are asked when the block shows,
// never before and never regularly. What a hotkey or a profile sets comes with
// the live messages.

import { CdElement } from '../base/element.js';
import { html, live as liveValue, nothing, signal } from '../base/lit.js';
import { api, apiMaybe, on, reportError } from '../core.js';
import { messages } from '../lib/i18n.js';
import { isObj } from '../lib/util.js';
import '../kit/help.js';
import '../kit/slider.js';
import { now } from './now-state.js';

const t = messages('shell.monitors', {
  title: 'Monitor brightness',
  all: 'All',
  of: '{name}: brightness',
  noAnswer: 'No answer',
  hdr: 'In HDR many monitors ignore their brightness',
  failed: 'Couldn’t change the monitor’s brightness',
  about: 'About the monitors’ brightness',
  aboutOwn: 'The setting of the monitor’s own menu. The monitor keeps it.',
  aboutHdr: 'In HDR, or with dynamic contrast on, many monitors ignore it.',
  aboutNone: 'No answer: turn on DDC/CI in the monitor’s menu. Some docks and adapters don’t pass it on, and monitors that show the same picture can’t be set.',
});

const PATH = '/api/displays/brightness';
/** The slider for every monitor. */
const ALL = '';

/**
 * A monitor of `GET /api/displays/brightness`: its brightness in percent, null while it
 * isn't known; `error` says why it can't be read.
 * @typedef {{ id: string, name: string, hdr?: boolean, level: number | null, error?: string | null }} Monitor
 */

/** The monitors, for every block shown. */
const monitors = signal(/** @type {Monitor[]} */ ([]));

/** What the user set and isn't sent yet, by monitor (or {@link ALL}). @type {Map<string, number>} */
const wishes = new Map();
let sending = false;

/** The monitors as the service says; where the user goes on moving a slider, theirs stays. @param {unknown} list */
function take(list) {
  if (!Array.isArray(list)) return;
  monitors.value = list.filter((m) => isObj(m) && typeof m.id === 'string').map((m) => {
    const wish = wishes.get(m.id) ?? wishes.get(ALL);
    return wish !== undefined && typeof m.level === 'number' ? { ...m, level: wish } : m;
  });
}
on('monitors', take);

/** Reads them; `fresh`: the monitors are asked, else what the service knows. @param {boolean} fresh */
async function read(fresh) {
  const v = await apiMaybe(fresh ? PATH : `${PATH}?fresh=false`).catch(() => null);
  if (v?.supported) take(v.monitors);
}

/** Sends what was set: one request at a time, the newest value of each. */
async function send() {
  if (sending) return;
  sending = true;
  for (let next = wishes.entries().next(); !next.done; next = wishes.entries().next()) {
    const [id, level] = next.value;
    wishes.delete(id);
    try {
      take((await api.put(PATH, { ...(id === ALL ? {} : { id }), level }))?.monitors);
    } catch (e) {
      reportError(e, t('failed'));
      await read(false);
    }
  }
  sending = false;
}

/** The user moves a slider. @param {string} id @param {number} level */
function set(id, level) {
  if (id === ALL) wishes.clear();
  wishes.set(id, level);
  monitors.value = monitors.value.map((m) => (typeof m.level === 'number' && (id === ALL || m.id === id) ? { ...m, level } : m));
  void send();
}

export class CdMonitors extends CdElement {
  connectedCallback() {
    super.connectedCallback();
    // Shown: the popover or the sheet it is in opened.
    const seen = new IntersectionObserver((entries) => {
      if (!entries.at(-1)?.isIntersecting) return;
      // The names first where there are none yet: a monitor may take seconds.
      (monitors.value.length ? Promise.resolve() : read(false)).then(() => read(true));
    });
    seen.observe(this);
    this.life.addEventListener('abort', () => seen.disconnect());
  }

  /** @param {string} id @param {string} name @param {number} level */
  #slider(id, name, level) {
    return html`<cd-slider label=${t('of', { name })} hide-label percent .value=${liveValue(level / 100)}
      @input=${(/** @type {any} */ e) => set(id, Math.round(Number(e.currentTarget.value) * 100))}></cd-slider>`;
  }

  /** @param {Monitor} m */
  #end(m) {
    if (typeof m.level === 'number') return this.#slider(m.id, m.name, m.level);
    return html`<span class="shell-monitors-none" title=${m.error || nothing}>${m.error ? t('noAnswer') : '…'}</span>`;
  }

  render() {
    const list = monitors.value;
    // Only the PC Candela runs on may set them.
    if (!list.length || !now.value.here) return nothing;
    const levels = list.map((m) => m.level).filter((l) => typeof l === 'number');
    const all = levels.length > 1 ? Math.round(levels.reduce((a, b) => a + b, 0) / levels.length) : null;
    return html`<div class="shell-monitors" role="group" aria-label=${t('title')}>
      <p class="shell-monitors-title">${t('title')}<cd-help label=${t('about')} .text=${[t('aboutOwn'), t('aboutHdr'), t('aboutNone')]}></cd-help></p>
      ${all === null ? nothing : html`<div class="shell-monitors-row" data-monitor="all"><span class="shell-monitors-name">${t('all')}</span>${this.#slider(ALL, t('all'), all)}</div>`}
      ${list.map((m) => html`<div class="shell-monitors-row" data-monitor=${m.id}><span class="shell-monitors-name" title=${m.name}><span>${m.name}</span>${m.hdr
        ? html`<small title=${t('hdr')}>${'HDR'}</small>` : nothing}</span>${this.#end(m)}</div>`)}
    </div>`;
  }
}
customElements.define('cd-monitors', CdMonitors);
