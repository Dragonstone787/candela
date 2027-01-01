// @ts-check
// <cd-fans>: fans and pumps with their speed and the duty they are driven at;
// one that stands while it is driven is flagged. <cd-channel-row>: one channel
// as a row of a board, with its speed, duty, recent speed, mode and what it
// runs on.

import { CdElement, icon } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { tileText, fmtNumber, tileHead } from './tile.js';
import { messages } from '../lib/i18n.js';
import './sparkline.js';

/** The fans' words, in one place for translating. */
const t = messages('shell.kit.fans', {
  label: 'Fans and pumps',
  name: 'Name',
  speed: 'Speed',
  duty: 'Set to',
  stopped: 'Stopped',
  someStopped: '{n} stopped',
  off: 'Off',
  // The head's count: "3 fans · 1 pump".
  fans: { one: '{n} fan', other: '{n} fans' },
  pumps: { one: '{n} pump', other: '{n} pumps' },
  // A channel's speed when it has none.
  noRpm: 'No speed reading',
});

/**
 * A fan or a pump: its speed (rpm) and the duty it is driven at (0–100 %).
 * `stopped` flags one that stands while it is driven; without it, rpm 0 with a
 * duty above 0 counts as stopped. rpm 0 at duty 0 is off, which is fine.
 * `group` (the device's name) heads the fans next to it that share it.
 * @typedef {{ key: string, label: string, kind?: 'fan' | 'pump', rpm?: number | null, duty?: number | null, stopped?: boolean, title?: string, group?: string }} Fan
 */

/** @param {Fan} f */
export function fanState(f) {
  const rpm = typeof f.rpm === 'number' && Number.isFinite(f.rpm) ? f.rpm : null;
  const duty = typeof f.duty === 'number' && Number.isFinite(f.duty) ? f.duty : null;
  const stopped = f.stopped ?? (rpm === 0 && duty !== null && duty > 0);
  const off = !stopped && rpm === 0 && (duty === null || duty === 0);
  return { rpm, duty, stopped, off };
}

/**
 * Fans and pumps, a row each: the icon of its kind, its name, its speed, and a
 * bar of its duty with the number (nothing where no duty is known). Fans with
 * a `group` are listed under it. A fan that stands while it is driven shows
 * "Stopped" in the colour of trouble, with an icon, and the head says how many
 * do. `label` heads it, with the count of fans and pumps at the end; `href`
 * makes the label a link (to Cooling).
 *
 * For screen readers it is a table: name, speed, duty. Nothing is read out
 * when the speeds change.
 */
export class CdFans extends CdElement {
  static properties = {
    fans: { attribute: false },
    label: {},
    icon: {},
    href: {},
    loading: { type: Boolean, reflect: true },
    fill: { type: Boolean, reflect: true },
  };

  constructor() {
    super();
    /** @type {Fan[]} */
    this.fans = [];
    this.label = t('label');
    this.icon = 'fan';
    this.href = '';
    this.loading = false;
    this.fill = false;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'fans';
    this.setAttribute('kind', 'fan');
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    if (changed.has('fans')) {
      if (this.fans.some((f) => fanState(f).stopped)) this.dataset.tone = 'bad'; else delete this.dataset.tone;
    }
  }

  render() {
    const pumps = this.fans.filter((f) => f.kind === 'pump').length;
    const stopped = this.fans.filter((f) => fanState(f).stopped).length;
    const tone = stopped ? 'bad' : '';
    const noDuty = this.fans.every((f) => fanState(f).duty === null);
    const row = (/** @type {Fan} */ f) => {
      const s = fanState(f);
      const rpm = s.stopped ? t('stopped') : s.off ? t('off') : s.rpm === null ? tileText('noValue') : `${fmtNumber(s.rpm, { digits: 0 })} rpm`;
      return html`<div class="kit-fan" role="row" data-tone=${s.stopped ? 'bad' : nothing} ?data-off=${s.off} title=${f.title || nothing}>
        <span class="kit-fan-name" role="rowheader">${icon(s.stopped ? 'warn' : f.kind === 'pump' ? 'pump' : 'fan', 'kit-fan-icon')}<span class="kit-fan-label">${f.label}</span></span>
        <span class="kit-fan-rpm" role="cell">${rpm}</span>
        <span class="kit-fan-duty" role="cell">${s.duty === null ? nothing : html`<span class="kit-fan-bar" aria-hidden="true"><i .style=${`--v: ${Math.min(1, Math.max(0, s.duty / 100))}`}></i></span><span class="kit-fan-pct">${fmtNumber(s.duty, { digits: 0 })} %</span>`}</span>
      </div>`;
    };
    /** @type {{ name: string, fans: Fan[] }[]} */
    const groups = [];
    for (const f of this.fans) {
      const last = groups[groups.length - 1];
      if (last && last.name === (f.group || '')) last.fans.push(f); else groups.push({ name: f.group || '', fans: [f] });
    }
    return html`${tileHead({ label: this.label, icon: this.icon, href: this.href, end: [this.fans.length - pumps ? t('fans', { n: this.fans.length - pumps }) : '', pumps ? t('pumps', { n: pumps }) : ''].filter(Boolean).join(' · '), tone, word: t('someStopped', { n: stopped }) })}
      ${this.loading ? html`<p class="kit-fans-loading"><span class="kit-skeleton"></span><span class="vh">${tileText('loading')}</span></p>` : html`<div class="kit-fans" role="table" aria-label=${this.label} ?data-no-duty=${noDuty}>
        <div class="vh" role="row"><span role="columnheader">${t('name')}</span><span role="columnheader">${t('speed')}</span><span role="columnheader">${t('duty')}</span></div>
        ${groups.some((g) => g.name)
          ? repeat(groups, (g, i) => `${i}:${g.name}`, (g) => html`<div class="kit-fan-group" role="rowgroup" aria-label=${g.name || nothing}>${g.name
            ? html`<div class="kit-fan-group-name" aria-hidden="true">${g.name}</div>` : nothing}${repeat(g.fans, (f) => f.key, row)}</div>`)
          : repeat(this.fans, (f) => f.key, row)}
      </div>`}`;
  }
}
customElements.define('cd-fans', CdFans);

/**
 * <cd-channel-row>: one fan or pump channel as a row of a board (Cooling's
 * channels, docs/develop/website.md, "The pages"), with the same columns as the rows
 * above and under it: the icon of its kind and its name (`heading`) with a few
 * words under it (`description`); its speed now (`rpm`); the duty it is driven
 * at as a bar and a number (`duty`, a number; null shows a dash); its speed
 * over the last minutes (`history`, a Series, over `span` ms, drawn from 0 to
 * `scale`); then the page's own content: `mode` (its choice) and `follows`
 * (what it runs on, with the reading).
 *
 * - The name is a button that opens and closes the channel (`open`, with
 *   `controls` the id of what it opens), and a click on the row anywhere but
 *   on its controls and links does the same: both send `toggle`.
 * - `tone`: "warn" or "bad", with `status` saying what is wrong ("Sensor
 *   lost", "Not spinning") in place of the description: the row is marked at
 *   its edge, and its icon and status take the tone's colour. A channel that
 *   stands while it is driven (rpm 0 at a duty above 0) counts as bad without
 *   being told, and says "Stopped".
 * - `kind`: "fan" or "pump"; `no-rpm`: it reports no speed; `locked`: its
 *   speed can't be set (a graphics card Candela may not set), shown quieter.
 *
 * Numbers are in tabular figures in columns of fixed width, so a new reading
 * changes no width. Lay the rows out in a container with `.kit-ch-board`; a
 * `.kit-ch-cols` line names the columns.
 */
export class CdChannelRow extends CdElement {
  static properties = {
    heading: {},
    description: {},
    status: {},
    tone: {},
    kind: {},
    rpm: { type: Number },
    duty: { type: Number },
    noRpm: { type: Boolean, attribute: 'no-rpm' },
    history: { attribute: false },
    span: { type: Number },
    scale: { type: Number },
    mode: { attribute: false },
    follows: { attribute: false },
    open: { type: Boolean, reflect: true },
    controls: {},
    locked: { type: Boolean, reflect: true },
  };

  constructor() {
    super();
    this.heading = '';
    this.description = '';
    this.status = '';
    /** @type {'' | 'warn' | 'bad'} */
    this.tone = '';
    /** @type {'fan' | 'pump'} */
    this.kind = 'fan';
    /** @type {number | null} */
    this.rpm = null;
    /** @type {number | null} */
    this.duty = null;
    this.noRpm = false;
    /** @type {import('../lib/series.js').Series | null} */
    this.history = null;
    this.span = 300000;
    this.scale = NaN;
    /** @type {unknown} */
    this.mode = nothing;
    /** @type {unknown} */
    this.follows = nothing;
    this.open = false;
    this.controls = '';
    this.locked = false;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'channel-row';
  }

  /** The tone and status shown: the owner's, or Stopped for one that stands while it is driven. */
  get shown() {
    if (this.tone) return { tone: this.tone, status: this.status };
    const s = fanState({ key: '', label: '', rpm: this.noRpm ? null : this.rpm, duty: this.duty });
    return s.stopped ? { tone: /** @type {'' | 'warn' | 'bad'} */ ('bad'), status: t('stopped') } : { tone: /** @type {'' | 'warn' | 'bad'} */ (''), status: this.status };
  }

  willUpdate() {
    const { tone } = this.shown;
    if (tone) this.dataset.tone = tone; else delete this.dataset.tone;
  }

  /** A click on the row that isn't on one of its controls or links opens or closes it. @param {Event} e */
  #rowClick(e) {
    const at = /** @type {Element} */ (e.target);
    if (at.closest('a, button, input, select, textarea, label, cd-select, cd-help, [role="button"]')) return;
    if (getSelection()?.toString()) return;
    this.dispatchEvent(new Event('toggle'));
  }

  render() {
    const { tone, status } = this.shown;
    const rpm = this.noRpm || typeof this.rpm !== 'number' || !Number.isFinite(this.rpm) ? null : this.rpm;
    const duty = typeof this.duty === 'number' && Number.isFinite(this.duty) ? this.duty : null;
    return html`<div class="kit-ch-row" @click=${(/** @type {Event} */ e) => this.#rowClick(e)}>
      <button type="button" class="kit-ch-name" aria-expanded=${this.open ? 'true' : 'false'} aria-controls=${this.controls || nothing}
        @click=${() => this.dispatchEvent(new Event('toggle'))}>
        ${icon('chev', 'kit-ch-chev')}${icon(tone ? 'warn' : this.kind === 'pump' ? 'pump' : 'fan', 'kit-ch-kind')}
        <span class="kit-ch-text"><span class="kit-ch-heading">${this.heading}</span>${status
          ? html`<span class="kit-ch-status">${status}</span>`
          : this.description ? html`<span class="kit-ch-desc">${this.description}</span>` : nothing}</span>
      </button>
      <span class="kit-ch-rpm" title=${rpm === null ? t('noRpm') : nothing}>${rpm === null
        ? html`<span class="kit-ch-none">${tileText('noValue')}</span>`
        : /* i18n-ignore: a unit */ html`<b>${fmtNumber(rpm, { digits: 0 })}</b><span class="kit-ch-unit">rpm</span>`}${duty === null ? nothing
        : html`<span class="kit-ch-rpm-duty"><span aria-hidden="true">·</span><span class="vh">${t('duty')} </span>${fmtNumber(duty, { digits: 0 })} %</span>`}</span>
      <span class="kit-ch-duty">${duty === null ? html`<span class="kit-ch-none">${tileText('noValue')}</span>`
        : html`<span class="kit-ch-bar" aria-hidden="true"><i .style=${`--v: ${Math.min(1, Math.max(0, duty / 100))}`}></i></span><span class="kit-ch-pct"><span class="vh">${t('duty')} </span>${fmtNumber(duty, { digits: 0 })} %</span>`}</span>
      <cd-sparkline class="kit-ch-spark" .data=${this.history} .span=${this.span} .min=${0} .max=${this.scale}
        tone=${tone || nothing}></cd-sparkline>
      <span class="kit-ch-mode">${this.mode}</span>
      <span class="kit-ch-follows">${this.follows}</span>
    </div>`;
  }

  /** @param {FocusOptions} [opts] */
  focus(opts) {
    /** @type {HTMLElement | null} */ (this.querySelector('.kit-ch-name'))?.focus(opts);
  }
}
customElements.define('cd-channel-row', CdChannelRow);
