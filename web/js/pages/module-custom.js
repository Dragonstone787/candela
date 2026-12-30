// @ts-check
// Custom hardware in a module's side sheet (pages/modules.js): the device types
// (components) and device rules its devices use, yours and Candela's own, with
// one Add menu. It reads `GET /api/components` and `GET /api/device-rules`.

import { CdElement, icon } from '../base/element.js';
import { html, live, nothing, repeat } from '../base/lit.js';
import { api, apiMaybe, reportError } from '../core.js';
import { clone, enc, num } from '../lib/util.js';
import { messages } from '../lib/i18n.js';
import { confirmDialog } from '../kit/dialog.js';
import { toast } from '../kit/toast.js';
import {
  componentFile, componentSlug, componentTemplate, openComponentEditor,
} from '../editors/components.js';
import { openRuleEditor } from '../editors/device-rule.js';
import { openImportDialog, shareItems, shareText } from '../editors/share.js';
import '../kit/button.js';
import '../kit/help.js';
import '../kit/menu.js';

/** The words it shows, in one place for translations. */
const t = messages('modules.custom', {
  title: 'Custom hardware',
  about: 'About custom hardware',
  help: 'Add a part or a device Candela doesn’t know yet, or import a file someone shared.',
  add: 'Add',
  addFull: 'Add custom hardware',
  onlyHere: 'Only on the PC Candela runs on',
  newDeviceType: 'New device type',
  newFanType: 'New fan type',
  newOneRing: 'New one-ring fan',
  newStrip: 'New strip',
  newRule: 'New device rule',
  importFile: 'Import a file…',
  deviceTypes: 'Device types',
  fanTypes: 'Fan types',
  typesHelp: 'The LED layout of a part on this module’s ports and channels: which LEDs, where, in which order.',
  rules: 'Device rules',
  notUsed: 'not used',
  rulesHelp: 'A rule opens a device Candela doesn’t know by its USB id as one it does: a new revision, or the same controller under another brand. Such devices need experimental drivers on.',
  none: 'None',
  own: 'Candela’s own',
  yours: 'Yours',
  version: 'version {n}',
  leds: { one: '{n} LED', other: '{n} LEDs' },
  like: 'like {name}',
  edit: 'Edit',
  editFull: 'Edit {name}',
  copyOf: 'Copy to change',
  copyName: '{name} (copy)',
  moreFor: 'More for {name}',
  delete: 'Delete',
  deleteTitle: 'Delete {name}?',
  deleteType: 'Devices that use it lose their layout until another one fits them.',
  deleteRule: 'Candela stops opening this device.',
  deleted: '{name} deleted',
  deleteFailed: 'Couldn’t delete {name}',
  openFailed: 'Couldn’t open {name}',
  typesFailed: 'Couldn’t read the device types: {error}',
  rulesFailed: 'Couldn’t read the device rules: {error}',
});

/** Corsair's modules with RGB channels and ports. */
const CORSAIR_RGB = ['corsair_lighting_node', 'corsair_commander_core'];
/** The modules whose controllers have plain ARGB ports. */
const ARGB = [...CORSAIR_RGB, 'asus_aura_usb', 'msi_mystic_light', 'gigabyte_rgb_fusion2', 'asrock_polychrome_usb', 'nzxt', 'thermaltake', 'cooler_master', 'razer'];

/** The modules whose devices a component with `fit` lights (as `modules::fit_modules`). @param {unknown} fit @returns {string[]} */
export function fitModules(fit) {
  const kind = String(fit).split(':')[0].trim();
  if (kind === 'corsair_rgb') return CORSAIR_RGB;
  if (kind === 'argb') return ARGB;
  if (kind === 'corsair_icue_link' || kind === 'lianli_wireless') return [kind];
  return [];
}
/** @param {unknown} fits @param {string} id */
export const fitsModule = (fits, id) => (Array.isArray(fits) ? fits : []).some((f) => fitModules(f).includes(id));

/** Whether a module's parts are fans, pump heads, blocks and strips alike, not fans only (Lian Li's wireless ones). @param {string} id */
const anyPart = (id) => id !== 'lianli_wireless';

/** The module of a USB id (`vid:pid`) among `modules`' devices. @param {any[]} modules @param {unknown} usb @returns {string | null} */
export const moduleOfUsb = (modules, usb) => {
  const [vid, pid] = String(usb || '').toLowerCase().split(':');
  return modules.find((m) => (m.devices || []).some((/** @type {any} */ d) => d.vid === vid && d.pid === pid))?.id || null;
};

/** Whether a module takes custom hardware. @param {any} m */
export const takesCustom = (m) => ['components', 'rules'].some((a) => (m?.adds || []).includes(a));

/**
 * One item of a list: its name, what it is, at most one button, and the rest in its
 * ⋯ menu.
 * @param {{ name: string, sub: (string | null | undefined | false)[], button?: unknown, menu?: any[] }} item
 */
function itemRow({ name, sub, button = nothing, menu = [] }) {
  const line = sub.filter(Boolean).join(' · ');
  return html`<li class="mb-item">
    <span class="mb-item-name" title=${name}>${name}</span>
    <span class="mb-item-sub" title=${line}>${line}</span>
    <span class="mb-item-act">${button}${menu.length ? html`<cd-menu label=${t('moreFor', { name })} placement="bottom-end" .items=${menu}>
      <cd-button small ghost icon-only icon="more" label=${t('moreFor', { name })}></cd-button></cd-menu>` : html`<span class="mb-nomenu"></span>`}</span>
  </li>`;
}

/** What the service says about broken files, and errors. @param {unknown[]} list */
export const problems = (list) => list.filter(Boolean).map((n) => html`<p class="mbs-problem" role="status">${icon('warn')}<span>${String(n)}</span></p>`);

/** @param {any} v @param {string} key @returns {any[]} */
const listOf = (v, key) => (Array.isArray(v?.[key]) ? v[key] : []);

/**
 * `module`: the module (`GET /api/modules`); `here`: on the PC Candela runs on
 * (saving needs that); `start`: the editor the address asks for (`{ fits }` a new
 * device type, `{ usb }` a new rule), opened once the files are read. `editor-closed`
 * (not bubbling) tells that it closed. With `lost` and no module: only the rule
 * files like no device Candela knows, which no module lists, so they can be deleted.
 */
class ModuleCustom extends CdElement {
  static properties = {
    module: { attribute: false },
    here: { attribute: false },
    start: { attribute: false },
    lost: { attribute: false },
    comps: { state: true },
    rules: { state: true },
    unfolded: { state: true },
  };

  constructor() {
    super();
    /** @type {any} */
    this.module = null;
    this.here = true;
    /** @type {{ fits?: string, usb?: string } | null} */
    this.start = null;
    this.lost = false;
    /** `GET /api/components`, or `{ error }`; null until read. @type {any} */
    this.comps = null;
    /** `GET /api/device-rules`, the same way. @type {any} */
    this.rules = null;
    this.unfolded = false;
    /** The start already opened (JSON). */
    this.opened = '';
  }

  connectedCallback() {
    super.connectedCallback();
    this.reload();
  }

  async reload() {
    /** @param {PromiseSettledResult<any>} r */
    const got = (r) => (r.status === 'fulfilled' ? r.value ?? {} : { error: r.reason?.message || String(r.reason) });
    const [c, r] = await Promise.allSettled([api.get('/api/components'), apiMaybe('/api/device-rules')]);
    this.comps = got(c);
    this.rules = got(r);
  }

  /** Something was saved or removed: read again, and tell the page. */
  #changed() {
    this.reload();
    this.dispatchEvent(new Event('changed'));
  }

  get types() { return (this.module?.adds || []).includes('components'); }
  get ruled() { return (this.module?.adds || []).includes('rules'); }

  /** The devices a rule can stand for: those the service says a rule may name (`rule_like`). */
  get likes() {
    return listOf(this.module, 'devices').filter((d) => d.rule_like).map((d) => ({ name: d.name, vid: d.vid, pid: d.pid }));
  }

  updated() {
    if (!this.start || !this.comps) return;
    const key = JSON.stringify(this.start);
    if (key === this.opened) return;
    this.opened = key;
    const dlg = this.here && (this.start.fits && this.types ? this.newType('fan2', [this.start.fits]) : this.start.usb != null && this.ruled ? this.newRule(this.start.usb) : null);
    const closed = () => { this.opened = ''; this.dispatchEvent(new Event('editor-closed')); };
    if (dlg) /** @type {HTMLElement} */ (dlg).addEventListener('close', closed, { once: true });
    else closed();
  }

  /** @param {string} kind @param {string[]} [fits] */
  newType(kind, fits = CORSAIR_RGB.includes(this.module.id) ? ['corsair_rgb'] : ARGB.includes(this.module.id) ? ['argb'] : []) {
    return openComponentEditor({ def: componentTemplate(kind, fits), onSaved: () => this.#changed() });
  }

  /** @param {string} [usb] */
  newRule(usb) {
    return openRuleEditor({ likes: this.likes, usb, vendor: this.module.vendor, onSaved: () => this.#changed() });
  }

  /** @param {any} c @param {boolean} copy */
  async #editType(c, copy) {
    try {
      const r = await api.get(`/api/components/${enc(c.id)}`);
      const def = clone(r.component);
      if (copy) {
        def.name = t('copyName', { name: def.name });
        def.id = componentSlug(def.name);
        def.version = 1;
        if (r.source === 'built_in') def.author = '';
      }
      openComponentEditor({ def, existing: copy ? null : c.id, onSaved: () => this.#changed() });
    } catch (e) { reportError(e, t('openFailed', { name: c.name })); }
  }

  /** Deletes a file of yours. @param {'components' | 'device-rules'} what @param {any} x */
  async #delete(what, x) {
    const ok = await confirmDialog({
      heading: t('deleteTitle', { name: x.name }),
      message: t(what === 'components' ? 'deleteType' : 'deleteRule'),
      confirm: t('delete'),
    });
    if (!ok) return;
    try {
      await api.del(`/api/${what}/${enc(x.id)}`);
      toast(t('deleted', { name: x.name }), { kind: 'ok' });
      this.#changed();
    } catch (e) { reportError(e, t('deleteFailed', { name: x.name })); }
  }

  /** @param {'components' | 'device-rules'} what @param {any} x */
  #deleteItem(what, x) {
    return [{ separator: true }, { label: t('delete'), icon: 'trash', danger: true, disabled: !this.here, run: () => this.#delete(what, x) }];
  }

  /** @param {any} x @param {() => void} run */
  #editButton(x, run) {
    return html`<cd-button small ghost label=${t('edit')} full-label=${t('editFull', { name: x.name })} ?disabled=${!this.here}
      title=${this.here ? nothing : t('onlyHere')} @click=${run}></cd-button>`;
  }

  /** @param {any} c */
  #typeRow(c) {
    const own = c.source === 'user';
    return itemRow({
      name: c.name,
      sub: [own ? t('yours') : c.vendor, t('leds', { n: num(c.led_count) }), c.version > 1 && t('version', { n: c.version }), [c.fits_text].flat().join(', ')],
      button: own ? this.#editButton(c, () => this.#editType(c, false)) : nothing,
      menu: [
        { label: t('copyOf'), icon: 'dup', disabled: !this.here, run: () => this.#editType(c, true) },
        { separator: true },
        ...shareItems({ file: async () => {
          const f = /** @type {any} */ (componentFile((await api.get(`/api/components/${enc(c.id)}`)).component));
          return { name: `${f.id}.json`, text: shareText(f) };
        } }),
        ...(own ? this.#deleteItem('components', c) : []),
      ],
    });
  }

  /** @param {any} r */
  #ruleRow(r) {
    return itemRow({
      name: r.name,
      sub: [t('yours'), r.usb, t('like', { name: r.like_name || r.like })],
      button: this.#editButton(r, () => openRuleEditor({ rule: r.rule, likes: this.likes, onSaved: () => this.#changed() })),
      menu: [
        ...shareItems({ file: () => ({ name: `${r.id}.json`, text: shareText(r.rule) }) }),
        ...this.#deleteItem('device-rules', r),
      ],
    });
  }

  /** A file of yours that reads as a rule but can't be used (why: its note above the list): it can be deleted. @param {any} r */
  #refusedRow(r) {
    return itemRow({
      name: r.name,
      sub: [t('yours'), t('notUsed'), r.usb, t('like', { name: r.like_name || r.like })],
      menu: this.#deleteItem('device-rules', r).slice(1),
    });
  }

  /** What Add offers. */
  #addItems() {
    const kinds = [...(this.types ? ['component'] : []), ...(this.ruled ? ['device'] : [])];
    return [
      ...(this.types ? [
        { label: anyPart(this.module.id) ? t('newDeviceType') : t('newFanType'), icon: 'k-cooler', run: () => { this.newType('fan2'); } },
        { label: t('newOneRing'), icon: 'fan', run: () => { this.newType('fan1'); } },
        { label: t('newStrip'), icon: 'k-strip', run: () => { this.newType('strip'); } },
      ] : []),
      ...(this.ruled ? [{ label: t('newRule'), icon: 'link', disabled: !this.likes.length, run: () => { this.newRule(); } }] : []),
      { separator: /** @type {const} */ (true) },
      { label: t('importFile'), icon: 'folder', run: () => { openImportDialog({ kinds, onSaved: () => this.#changed() }); } },
    ];
  }

  /** @param {string} title @param {string} about @param {any[]} list @param {(x: any) => unknown} row */
  #part(title, about, list, row) {
    return html`<div class="mbs-sub"><h4>${title}</h4><cd-help label=${title} .text=${about}></cd-help>${list.length ? nothing : html`<span class="mbs-n">${t('none')}</span>`}</div>
      ${list.length ? html`<ul class="mb-items">${repeat(list, (x) => x.id, row)}</ul>` : nothing}`;
  }

  /** The rule files like no device Candela knows (no module): why, and each with Delete. */
  #lostFiles() {
    const lost = listOf(this.rules, 'refused').filter((r) => !r.module);
    if (!lost.length) return nothing;
    return html`<section class="mb-sec" data-part="lost-rules" aria-label=${t('rules')}>
      <div class="mb-sec-head"><h2>${t('rules')}</h2><cd-help label=${t('rules')} .text=${t('rulesHelp')}></cd-help></div>
      ${problems(lost.map((r) => r.note))}
      <ul class="mb-items">${repeat(lost, (r) => r.id, (r) => this.#refusedRow(r))}</ul>
    </section>`;
  }

  render() {
    if (this.lost && !this.module) return this.rules ? this.#lostFiles() : nothing;
    const m = this.module;
    if (!m || !this.comps || !this.rules) return nothing;
    const known = listOf(this.comps, 'components').filter((c) => fitsModule(c.fits, m.id));
    const builtIn = known.filter((c) => c.source === 'built_in');
    const rules = listOf(this.rules, 'rules').filter((r) => r.module === m.id);
    // Rule files for this module's devices that can't be used: listed, so they can be deleted.
    const refused = listOf(this.rules, 'refused').filter((r) => r.module === m.id);
    return html`<section class="mbs-part" data-part="custom" aria-label=${t('title')}>
      <div class="mbs-head"><h3>${t('title')}</h3><cd-help label=${t('about')} .text=${t('help')}></cd-help><span class="mbs-grow"></span>
        <cd-menu label=${t('addFull')} placement="bottom-end" .items=${this.#addItems()}>
          <cd-button small icon="plus" label=${t('add')} full-label=${t('addFull')} ?disabled=${!this.here} title=${this.here ? nothing : t('onlyHere')}></cd-button></cd-menu></div>
      ${problems([this.types && this.comps.error && t('typesFailed', { error: this.comps.error }), ...(this.types ? listOf(this.comps, 'notes') : []),
    this.ruled && this.rules.error && t('rulesFailed', { error: this.rules.error }), ...(this.ruled ? listOf(this.rules, 'notes') : refused.map((r) => r.note))])}
      ${this.types ? html`${this.#part(anyPart(m.id) ? t('deviceTypes') : t('fanTypes'), t('typesHelp'), known.filter((c) => c.source !== 'built_in'), (c) => this.#typeRow(c))}
        ${builtIn.length ? html`<details class="mbs-fold" .open=${live(this.unfolded)} @toggle=${(/** @type {Event} */ e) => { this.unfolded = /** @type {HTMLDetailsElement} */ (e.currentTarget).open; }}>
          <summary>${icon('chev')}${t('own')}<span class="mbs-n">${builtIn.length}</span></summary>
          ${this.unfolded ? html`<ul class="mb-items">${repeat(builtIn, (c) => c.id, (c) => this.#typeRow(c))}</ul>` : nothing}</details>` : nothing}` : nothing}
      ${this.ruled || refused.length ? this.#part(t('rules'), t('rulesHelp'), [...rules, ...refused], (r) => (r.reason ? this.#refusedRow(r) : this.#ruleRow(r))) : nothing}
    </section>`;
  }
}
customElements.define('cd-module-custom', ModuleCustom);
