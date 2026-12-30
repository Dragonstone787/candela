// @ts-check
// What a profile sets on mice (pages/profiles.js, the open profile's sheet): DPI
// stages, polling rate, motion sync. Every option its driver marks `for_now` is a
// row, empty while the profile leaves it; a choice is saved at once (`PUT
// /api/profiles/{name}/settings`, `devices`, read again right before so only that
// mouse changes). A mouse on its cable and through its
// receiver (`itself`) is one mouse here.
//
//   <cd-profile-devices .name=${name} .settings=${settings} .devices=${store.devices} @saved=${…}></cd-profile-devices>
//
// `devices`: `GET /api/devices`. `settings`: `GET /api/profiles/{name}/settings`. Event `saved` (detail: the
// settings as the service answers them).

import { CdElement } from '../base/element.js';
import { html, live, nothing } from '../base/lit.js';
import { api, reportError } from '../core.js';
import { onThisPc } from '../shell.js';
import { optionName, optionText } from '../lib/device-words.js';
import { fmtNum, humanize } from '../lib/format.js';
import { messages } from '../lib/i18n.js';
import { enc, isObj } from '../lib/util.js';
import { mergeMap, saveMerged } from '../lib/list-change.js';
import '../kit/display.js';
import '../kit/help.js';
import '../kit/number.js';
import '../kit/select.js';

/** The words it shows, in one place for translations. */
const t = messages('profiles.devices', {
  mouse: 'Mouse',
  help: 'Set two seconds after the profile starts, until it ends: nothing is saved on the mouse. Its own values come back when a profile that doesn’t set them runs, when Candela stops, or when the mouse loses power. A change on the mouse’s own page wins until the profile starts again.',
  asIs: 'As it is',
  on: 'On',
  off: 'Off',
  of: '{what} of {name}',
  notConnected: '{name} (not connected)',
  changed: 'Changed since',
  changedTitle: 'Changed on the mouse since: that stays.',
  waiting: 'Waits',
  waitingTitle: 'The mouse doesn’t answer: it is set once it does.',
  failed: 'Failed',
  saveFailed: 'Couldn’t save it',
});

/** The options a profile can set. @param {any} d @returns {any[]} */
const settable = (d) => (Array.isArray(d?.options) ? d.options.filter((/** @type {any} */ o) => o?.for_now) : []);

/**
 * The mice to show, each once: the connection the profile names, else one that runs.
 * @param {any[]} devices  As in `GET /api/devices`. @param {Record<string, object>} set  The profile's `devices`.
 */
export function miceOf(devices, set) {
  /** @type {Map<string, any>} */
  const by = new Map();
  const better = (/** @type {any} */ d) => (set[d.id] ? 2 : 0) + (d.status?.state === 'running' ? 1 : 0);
  for (const d of devices.filter((x) => isObj(x) && settable(x).length)) {
    const key = d.itself || d.id;
    if (!by.has(key) || better(d) > better(by.get(key))) by.set(key, d);
  }
  return [...by.values()];
}

export class CdProfileDevices extends CdElement {
  static properties = { name: {}, settings: { attribute: false }, devices: { attribute: false } };

  constructor() {
    super();
    this.name = '';
    /** @type {any} */
    this.settings = null;
    /** @type {any} */
    this.devices = null;
  }

  render() {
    const x = this.settings;
    const set = isObj(x?.devices) ? x.devices : {};
    const devices = Array.isArray(this.devices) ? this.devices : [];
    const mice = miceOf(devices, set);
    const gone = Object.keys(set).filter((id) => !mice.some((d) => d.id === id)).map((id) => this.#gone(id, set[id], devices));
    if (!x || !(mice.length + gone.length)) return nothing;
    return html`<section class="pfs-part" data-part="devices">
      <div class="pfs-head"><h3>${t('mouse')}</h3><cd-help label=${t('mouse')} .text=${t('help')}></cd-help></div>
      ${[...mice, ...gone].map((d) => this.#mouse(d, isObj(set[d.id]) ? set[d.id] : {}))}
    </section>`;
  }

  /** A mouse that isn't there: what the profile sets on it, to be taken out. @param {string} id @param {any} values @param {any[]} devices */
  #gone(id, values, devices) {
    const name = devices.find((d) => d.id === id)?.name || id;
    const options = Object.entries(isObj(values) ? values : {}).map(([key, value]) => ({ key, label: humanize(key), type: 'choice', options: [value] }));
    return { id, name: t('notConnected', { name }), options: options.map((o) => ({ ...o, for_now: true })), absent: true };
  }

  /** @param {any} d @param {Record<string, any>} mine */
  #mouse(d, mine) {
    const st = this.settings.active && isObj(this.settings.device_status?.[d.id]) ? this.settings.device_status[d.id] : null;
    return html`<div class="pfs-mouse" data-device=${d.id}>
      <div class=${d.absent ? 'pfs-mouse-name is-absent' : 'pfs-mouse-name'}><span title=${d.name}>${d.name}</span>${st ? this.#state(st) : nothing}</div>
      <dl class="pfs-kv pfs-displays">${settable(d).map((o) => html`<div>
        <dt title=${o.help ? optionText(o.help) : nothing}>${optionName(o)}</dt>
        <dd>${this.#control(d, o, mine[o.key])}</dd></div>`)}</dl>
    </div>`;
  }

  /** @param {any} d @param {any} o @param {any} value  What the profile sets; undefined when it doesn't. */
  #control(d, o, value) {
    const label = t('of', { what: optionName(o), name: d.name });
    const off = !onThisPc();
    if (o.type === 'number') {
      return html`<cd-number nullable label=${label} hide-label data-role=${o.key} placeholder=${t('asIs')} .value=${live(value ?? null)}
        min=${o.min} max=${o.max} step=${Math.max(o.step || 1, o.max > 1000 ? 50 : 1)} decimals="0" unit=${o.unit ? optionText(o.unit) : nothing} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => this.#set(d, o.key, /** @type {any} */ (e.target).value ?? undefined)}></cd-number>`;
    }
    const list = o.type === 'bool' ? [true, false] : Array.isArray(o.options) ? o.options : [];
    const word = (/** @type {any} */ v) => (typeof v === 'boolean' ? t(v ? 'on' : 'off') : typeof v === 'number' ? fmtNum(v, 3) : optionText(v));
    const at = list.indexOf(value);
    return html`<cd-select small data-role=${o.key} label=${label} hide-label ?disabled=${off} .value=${live(at < 0 ? '' : String(at))}
      .options=${[{ value: '', label: t('asIs') }, ...list.map((/** @type {any} */ v, /** @type {number} */ i) => ({ value: String(i), label: word(v) }))]}
      @change=${(/** @type {Event} */ e) => { const v = /** @type {any} */ (e.target).value; this.#set(d, o.key, v === '' ? undefined : list[Number(v)]); }}></cd-select>`;
  }

  /** What became of it while the profile runs: a short word, its reason in the tooltip. @param {any} st */
  #state(st) {
    switch (st.state) {
      case 'changed': return html`<cd-badge title=${t('changedTitle')}>${t('changed')}</cd-badge>`;
      case 'not_answering': return html`<cd-badge title=${t('waitingTitle')}>${t('waiting')}</cd-badge>`;
      case 'failed': return html`<cd-badge tone="warn" title=${st.error || nothing}>${t('failed')}</cd-badge>`;
      default: return nothing;
    }
  }

  /** Sets an option in the profile; shown at once. @param {any} d @param {string} key @param {any} value  undefined leaves it as it is. */
  async #set(d, key, value) {
    const x = this.settings;
    const before = isObj(x.devices) ? x.devices : {};
    if (before[d.id]?.[key] === value) return;
    const mine = JSON.parse(JSON.stringify({ ...before[d.id], [key]: value }));
    const devices = { ...before, [d.id]: mine };
    if (!Object.keys(mine).length) delete devices[d.id];
    x.devices = devices;
    this.requestUpdate();
    const name = this.name;
    try {
      // Read again right before: only this device changes, the others stay as set elsewhere.
      const { answer: saved } = await saveMerged({
        read: () => api.get(`/api/profiles/${enc(name)}/settings`),
        merge: (now) => ({ devices: mergeMap(before, devices, isObj(now?.devices) ? now.devices : {}) }),
        write: (body) => api.put(`/api/profiles/${enc(name)}/settings`, body),
      });
      this.dispatchEvent(new CustomEvent('saved', { detail: saved }));
    } catch (e) {
      x.devices = before;
      this.requestUpdate();
      reportError(e, t('saveFailed'));
    }
  }
}

customElements.define('cd-profile-devices', CdProfileDevices);
