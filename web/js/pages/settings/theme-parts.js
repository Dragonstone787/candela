// @ts-check
// Settings → Appearance → Parts of "<theme>" (docs/design/ui-plan.md, 6.8): the
// theme's two colours, with "Make my own from these"; the palette found in it;
// what each part of Candela uses, where each colour came from and whether it was
// made readable. Any colour can be changed, from the palette or any colour: it
// shows at once and is kept for that theme, as Candela's own key (the
// appearance's `parts`, docs/develop/api/themes.md). The parts can be reset, and the theme
// exported as a file VS Code opens.
//
// A part's colours open in a side sheet that leaves the page in view, so each
// change shows on the page beside it as it is made.

import { CdElement } from '../../base/element.js';
import { html, nothing, repeat } from '../../base/lit.js';
import { api } from '../../lib/api.js';
import { enc } from '../../lib/util.js';
import { openDialog } from '../../kit/dialog.js';
import { toast } from '../../kit/toast.js';
import '../../kit/card.js';
import '../../kit/layout.js';
import '../../kit/list.js';
import '../../kit/button.js';
import '../../kit/input.js';
import '../../kit/display.js';
import '../../kit/sheet.js';
import '../../kit/colour.js';
import '../../kit/part-row.js';
import '../../kit/theme-card.js';
import { asPalette } from '../../kit/harvest.js';
import { appearance, changeAppearance, engine, loadTheme, loadThemes, previewAppearance, resolveFor, themeCssOf, themeList } from '../../theme/appearance.js';
import { showAdded } from './theme-import.js';
import { fromText, partName, roleName } from './theme-words.js';
import { inSentence, messages } from '../../lib/i18n.js';

/** @typedef {import('../../theme/engine.js').Resolved} Resolved */
/** @typedef {typeof import('../../theme/engine.js')} Engine */
/** @typedef {import('../../theme/appearance.js').Appearance} Appearance */

/** The words it shows, in one place for translations. */
const tr = messages('settings.theme-parts', {
  partsOf: 'Parts of “{name}”',
  parts: 'Parts of the theme',
  readingTheme: 'Reading the theme…',
  partsHelp: 'Every colour Candela uses, and where it came from in the theme. Pick another from the theme\'s palette or any colour: it shows at once and is kept for this theme. Colours too faint to read are made readable, unless the theme\'s exact colours are on.',
  twoColours: 'Its two colours',
  twoColoursText: 'Candela can make a theme of your own from them.',
  background: 'Background',
  accent: 'Accent',
  makeOwnFrom: 'Make my own from these…',
  ownName: '{name}, mine',
  palette: 'Palette',
  paletteText: 'The colours the theme uses, by family.',
  paletteOf: '{name}\'s palette',
  eachPart: 'What each part uses',
  partList: 'Parts',
  colours: { one: '{n} colour', other: '{n} colours' },
  madeReadable: { one: '{n} made readable', other: '{n} made readable' },
  changed: { one: '{n} changed', other: '{n} changed' },
  partIn: '{part} in “{name}”',
  export: 'Export for VS Code',
  exported: 'Saved {file}, a colour theme VS Code opens.',
  notExported: 'Not exported: {why}',
  resetParts: 'Reset the parts',
  ownAgain: '{name} has its own colours again.',
  notSaved: 'Not saved: {why}',
  notReset: 'Not reset: {why}',
  makeOwn: 'Make my own',
  makeOwnText: 'Pick a background and an accent. Candela makes every other colour from them, readable everywhere, and saves them as a VS Code colour theme, so they look the same in VS Code.',
  name: 'Name',
  myTheme: 'My theme',
  preview: 'Preview',
  light: 'Light',
  dark: 'Dark',
  onBackground: 'on the background',
  cancel: 'Cancel',
  saveShow: 'Save and show it',
  saving: 'Saving…',
  on: 'on {role}',
  with: 'with {role}',
  onCanvas: 'on the page',
  onNav: 'on the navigation',
  onSurface1: 'on cards',
  onSurface2: 'on inputs',
  onSurface3: 'on selected rows',
  onPopover: 'on menus',
  onAccent: 'on the accent',
  onOk: 'on good',
  onWarn: 'on warning',
  onBad: 'on problem',
});

/** Ids the service keeps for itself (docs/develop/api/themes.md, PUT /api/themes/{id}). */
const RESERVED = new Set(['system', 'default', 'import', 'openvsx', 'safe', 'new', 'con', 'prn', 'aux', 'nul',
  ...[1, 2, 3, 4, 5, 6, 7, 8, 9].flatMap((i) => [`com${i}`, `lpt${i}`])]);
/** How long a colour still being chosen waits before it is saved. */
const SAVE_AFTER = 300;
/** What a colour is read on, in the picker's contrast line. */
const ON = /** @type {Record<string, string>} */ ({
  canvas: tr('onCanvas'), nav: tr('onNav'), 'surface-1': tr('onSurface1'), 'surface-2': tr('onSurface2'), 'surface-3': tr('onSurface3'),
  popover: tr('onPopover'), accent: tr('onAccent'), ok: tr('onOk'), warn: tr('onWarn'), bad: tr('onBad'),
});

/** A name as an id: "Ember, mine" → "ember-mine". @param {string} name */
export function slug(name) {
  const s = name.toLowerCase().normalize('NFKD').replace(/[̀-ͯ]/g, '').replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '').slice(0, 40).replace(/-+$/, '');
  return s || 'my-theme';
}

/** An id no theme has, from a name. @param {string} name @param {Iterable<string>} taken */
export function freeId(name, taken) {
  const used = new Set(taken);
  let base = slug(name);
  if (RESERVED.has(base)) base = `${base}-theme`;
  if (!used.has(base)) return base;
  for (let n = 2; ; n++) if (!used.has(`${base}-${n}`)) return `${base}-${n}`;
}

/** Saves a text file the browser downloads. @param {string} name @param {string} text */
function download(name, text) {
  const url = URL.createObjectURL(new Blob([text], { type: 'application/json' }));
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  a.hidden = true;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 10000);
}

/**
 * Saves theme `id` as a file VS Code opens, with the parts changed in Settings
 * and its custom CSS, and says so in a message.
 * @param {string} id
 */
export async function exportTheme(id) {
  const a = appearance.peek();
  try {
    const E = await engine();
    const t = await loadTheme(id);
    const css = t.css ? await themeCssOf(id) : '';
    const file = E.toVsCode({ ...t, colors: { ...t.colors, ...(a?.parts?.[id] || {}) } }, { nudges: !a?.exact?.includes(id), css });
    download(`${id}.json`, `${JSON.stringify(file, null, 2)}\n`);
    toast(tr('exported', { file: `${id}.json` }), { kind: 'ok' });
  } catch (e) {
    toast(tr('notExported', { why: e?.message || e }), { kind: 'error' });
  }
}

/** The last palette made for the colour picker, and the colours it was made from. */
let lastPalette = { of: '', list: /** @type {ReturnType<typeof asPalette>} */ ([]) };
/**
 * A theme's palette as the colour picker takes it. Each change shown makes the
 * theme again; while its colours are the same, the picker gets the same list
 * and doesn't draw its swatches again.
 * @param {Resolved} r
 */
function paletteOf(r) {
  const of = r.palette.all.map((s) => s.hex).join();
  if (lastPalette.of !== of) lastPalette = { of, list: asPalette(r.palette.all) };
  return lastPalette.list;
}

/**
 * The contrast a role's picker shows: the pair of the engine's report it is in
 * (a text on cards; the text on a background), or null for a role read on
 * nothing in particular.
 * @param {Engine} E @param {Resolved} r @param {string} role
 * @returns {{ with: string, need: number, label: string, as: 'text' | 'background' } | null}
 */
function contrastFor(E, r, role) {
  const solid = (/** @type {string} */ x) => {
    const c = E.parse(r.roles[x]);
    return c ? E.hex(c) : '';
  };
  const name = (/** @type {string} */ x) => inSentence(roleName(x));
  const read = r.pairs.filter((p) => p.fg === role);
  if (read.length) {
    const p = read.find((x) => x.bg === 'surface-1') || read[0];
    return { with: solid(p.bg), need: p.target, label: ON[p.bg] || tr('on', { role: name(p.bg) }), as: 'text' };
  }
  const under = r.pairs.filter((p) => p.bg === role);
  if (under.length) {
    const p = under.find((x) => x.fg === 'text') || under[0];
    return { with: solid(p.fg), need: p.target, label: tr('with', { role: name(p.fg) }), as: 'background' };
  }
  return null;
}

/**
 * "Make my own": a theme from a background and an accent, everything else made
 * by the engine and readable; saved as a theme of the user's and shown.
 * @param {{ name: string, background: string, accent: string, palette?: import('../../kit/swatches.js').SwatchColour[] }} start
 */
export async function makeOwn(start) {
  const E = await engine();
  let name = start.name;
  let background = start.background;
  let accent = start.accent;
  let saving = false;
  /** @type {{ roles: Record<string, string>, dark: boolean } | null} */
  let preview = null;
  const theme = () => E.fromTwo(name.trim() || tr('myTheme'), background, accent);
  const redo = () => {
    try {
      const t = theme();
      preview = { roles: E.resolve(t).roles, dark: t.type === 'dark' };
    } catch {
      preview = null;
    }
    d.requestUpdate();
  };
  const save = async () => {
    if (saving || !name.trim()) return;
    const t = theme();
    const id = freeId(t.name, (themeList.peek()?.themes || []).map((x) => x.id));
    saving = true;
    d.requestUpdate();
    try {
      await api.put(`/api/themes/${enc(id)}`, t);
    } catch (e) {
      saving = false;
      d.requestUpdate();
      toast(tr('notSaved', { why: e?.message || e }), { kind: 'error' });
      return;
    }
    d.close();
    await loadThemes().catch(() => {});
    await showAdded([{ id, name: t.name, type: t.type }]);
  };
  const palette = start.palette || [];
  const d = openDialog({
    heading: tr('makeOwn'),
    wide: true,
    body: () => html`<cd-stack>
      <cd-prose><p>${tr('makeOwnText')}</p></cd-prose>
      <cd-input label=${tr('name')} size="l" .value=${name} maxlength="48" required autofocus
        @input=${(/** @type {Event} */ e) => { name = String(/** @type {any} */ (e.target).value ?? ''); redo(); }}></cd-input>
      <cd-grid min="248px">
        <cd-section level="3" heading=${tr('background')}>
          <cd-colour-picker label=${tr('background')} .value=${background} .palette=${palette} original=${start.background}
            @input=${(/** @type {Event} */ e) => { background = /** @type {any} */ (e.target).value; redo(); }}></cd-colour-picker>
        </cd-section>
        <cd-section level="3" heading=${tr('accent')}>
          <cd-colour-picker label=${tr('accent')} .value=${accent} .palette=${palette} original=${start.accent}
            contrast-with=${background} contrast-need="3" contrast-label=${tr('onBackground')}
            @input=${(/** @type {Event} */ e) => { accent = /** @type {any} */ (e.target).value; redo(); }}></cd-colour-picker>
        </cd-section>
        <cd-section level="3" heading=${tr('preview')}>
          <cd-theme-card preview heading=${name.trim() || tr('myTheme')} tag=${preview?.dark ? tr('dark') : tr('light')} .roles=${preview?.roles || null}></cd-theme-card>
        </cd-section>
      </cd-grid>
    </cd-stack>`,
    footer: () => html`<cd-button label=${tr('cancel')} @click=${() => d.tryClose()}></cd-button>
      <cd-button primary label=${tr('saveShow')} busy-label=${tr('saving')} ?busy=${saving} ?disabled=${!name.trim()} @click=${save}></cd-button>`,
  });
  redo();
}

/**
 * The card "Parts of <theme>". `themeId` is the theme on show and `resolved` the
 * engine's view of it as it shows (the page makes it for the contrast report
 * too); `here` whether this screen may change it. Viewing and exporting are for
 * every screen.
 */
export class CdThemeParts extends CdElement {
  static properties = {
    here: { attribute: false },
    themeId: { attribute: false },
    resolved: { attribute: false },
    openPart: { state: true },
    base: { state: true },
  };

  constructor() {
    super();
    this.here = true;
    this.themeId = '';
    /** @type {Resolved | null} */
    this.resolved = null;
    /** The part whose colours are open in the sheet ('' for none). */
    this.openPart = '';
    /** The theme as it shows without its changed parts: each colour's original. @type {Resolved | null} */
    this.base = null;
    /** What `base` was made for. */
    this.baseFor = '';
    /** The engine, once loaded. @type {Engine | null} */
    this.E = null;
    /** A colour still being chosen is saved a moment after it stops changing. */
    this.timer = 0;
    /** @type {(() => void) | null} */
    this.unsaved = null;
  }

  connectedCallback() {
    super.connectedCallback();
    engine().then((E) => { this.E = E; this.requestUpdate(); });
    this.life.addEventListener('abort', () => this.flush());
  }

  /** @param {import('../../base/lit.js').PropertyValues<this>} changed */
  updated(changed) {
    super.updated(changed);
    if (changed.has('themeId') && changed.get('themeId')) this.flush();
    this.makeBase();
  }

  /**
   * The theme as it shows without its changed parts, for each colour's original:
   * `resolved` itself while it has none, else made once for the theme and the
   * settings that change its look.
   */
  async makeBase() {
    const a = appearance.peek();
    const id = this.themeId;
    const r = this.resolved;
    if (!a || !id || !r) return;
    if (!Object.keys(a.parts?.[id] || {}).length) {
      this.baseFor = '';
      if (this.base !== r) this.base = r;
      return;
    }
    const key = JSON.stringify([id, !!a.exact?.includes(id), a.accent, a.system?.accent ?? null]);
    if (this.baseFor === key) return;
    this.baseFor = key;
    // Until it comes, the rows offer the colours as they show.
    this.base = null;
    const own = await resolveFor({ ...a, parts: { ...a.parts, [id]: {} } }, id).catch(() => null);
    if (!this.life.aborted && this.baseFor === key && own) this.base = own;
  }

  get name() {
    return themeList.value?.themes.find((t) => t.id === this.themeId)?.name || this.themeId;
  }

  /* ─── Changes ─── */

  /** Saves a colour still being chosen now. */
  flush() {
    clearTimeout(this.timer);
    const run = this.unsaved;
    this.unsaved = null;
    run?.();
  }

  /**
   * The colour a role's row shows: the one picked for it (which may be made
   * readable after), else the theme's as it shows; see-through roles with alpha.
   * @param {string} role @param {Resolved} r
   */
  shown(role, r) {
    const E = /** @type {Engine} */ (this.E);
    const mine = appearance.value?.parts?.[this.themeId]?.[E.ownKey(role)];
    const c = E.parse(mine || r.roles[role]);
    if (!c) return '';
    return E.LAYERS.has(role) ? E.hexa(c) : E.hex(c);
  }

  /**
   * A colour picked for a role: it shows at once, and is saved now when it
   * counts, else a moment after it stops changing. The theme's own colour picked
   * again takes the change away.
   * @param {string} role @param {string} value @param {boolean} done
   */
  pick(role, value, done) {
    const a = appearance.peek();
    const E = this.E;
    const id = this.themeId;
    if (!a || !E || !id || !this.here) return;
    const c = E.parse(value);
    if (!c) return;
    const key = E.ownKey(role);
    const parts = { ...(a.parts?.[id] || {}) };
    const own = this.base && E.parse(this.base.roles[role]);
    if (own && E.hexa(own) === E.hexa(c)) delete parts[key];
    else parts[key] = E.hexa(c);
    /** @type {Partial<Appearance>} */
    const patch = { parts: { [id]: Object.keys(parts).length ? parts : null } };
    clearTimeout(this.timer);
    this.unsaved = () => { changeAppearance(patch).catch((e) => toast(tr('notSaved', { why: e?.message || e }), { kind: 'error' })); };
    if (done) this.flush();
    else {
      previewAppearance(patch);
      this.timer = window.setTimeout(() => this.flush(), SAVE_AFTER);
    }
  }

  /** The theme's own colour back for a role. @param {string} role */
  async back(role) {
    if (!this.E || !this.here) return;
    this.flush();
    const parts = { ...(appearance.peek()?.parts?.[this.themeId] || {}) };
    delete parts[this.E.ownKey(role)];
    try {
      await changeAppearance({ parts: { [this.themeId]: Object.keys(parts).length ? parts : null } });
    } catch (e) {
      toast(tr('notSaved', { why: e?.message || e }), { kind: 'error' });
    }
  }

  /** Every part back to the theme's own, with Undo. */
  async resetParts() {
    this.flush();
    const id = this.themeId;
    const before = appearance.peek()?.parts?.[id];
    if (!before || !this.here) return;
    try {
      await changeAppearance({ parts: { [id]: null } });
    } catch (e) {
      toast(tr('notReset', { why: e?.message || e }), { kind: 'error' });
      return;
    }
    toast(tr('ownAgain', { name: this.name }), {
      kind: 'ok',
      undo: () => { changeAppearance({ parts: { [id]: before } }).catch((e) => toast(tr('notSaved', { why: e?.message || e }), { kind: 'error' })); },
    });
  }

  /** The theme as a file for VS Code, with the parts changed here. */
  async exportTheme() {
    if (!this.themeId) return;
    this.flush();
    await exportTheme(this.themeId);
  }

  /* ─── The card and the sheet ─── */

  /** One colour as a row. @param {Engine} E @param {Resolved} r @param {string} role @param {string} [label] */
  row(E, r, role, label) {
    const parts = appearance.value?.parts?.[this.themeId] || {};
    const nudge = r.nudges.find((n) => n.role === role);
    const base = this.base || r;
    const own = E.parse(base.roles[role]);
    const layer = E.LAYERS.has(role);
    const contrast = contrastFor(E, r, role);
    return html`<cd-part-row label=${label || roleName(role)} data-role=${role}
      .value=${this.shown(role, r)} ?alpha=${layer} original=${own ? (layer ? E.hexa(own) : E.hex(own)) : ''}
      from=${fromText(r.from[role] || '')} .nudge=${nudge ? { from: nudge.from, to: nudge.to } : null}
      ?changed=${E.ownKey(role) in parts} ?disabled=${!this.here} .palette=${paletteOf(r)}
      contrast-with=${contrast?.with || ''} contrast-need=${contrast?.need ?? 4.5} contrast-label=${contrast?.label || ''}
      contrast-as=${contrast?.as || 'text'}
      @input=${(/** @type {Event} */ e) => this.pick(role, /** @type {any} */ (e.target).value, false)}
      @change=${(/** @type {Event} */ e) => this.pick(role, /** @type {any} */ (e.target).value, true)}
      @reset=${() => this.back(role)}></cd-part-row>`;
  }

  /** The sheet with one part's colours. @param {Engine} E @param {Resolved} r */
  sheet(E, r) {
    const part = E.PARTS.find((p) => p.id === this.openPart);
    return html`<cd-sheet heading=${part ? tr('partIn', { part: partName(part.id), name: this.name }) : ''} ?open=${!!part}
      .body=${() => (part ? html`<div>${repeat(part.roles, (role) => role, (role) => this.row(E, r, role))}</div>` : nothing)}
      @close=${() => { this.flush(); this.openPart = ''; }}></cd-sheet>`;
  }

  render() {
    const a = appearance.value;
    const E = this.E;
    const r = this.resolved;
    const heading = tr('partsOf', { name: this.name });
    if (!a || !E || !r || !this.themeId) return html`<cd-card level="3" data-part="card" heading=${tr('parts')}><cd-note text=${tr('readingTheme')}></cd-note></cd-card>`;
    const parts = a.parts?.[this.themeId] || {};
    const changed = Object.keys(parts).length;
    const solid = (/** @type {string} */ role) => this.shown(role, r).slice(0, 7);
    return html`<cd-card level="3" data-part="card" heading=${heading} help=${tr('partsHelp')}>
      <cd-stack gap="l">
        <cd-section level="3" heading=${tr('twoColours')} help=${tr('twoColoursText')}>
          <div>${this.row(E, r, 'canvas', tr('background'))}${this.row(E, r, 'accent', tr('accent'))}</div>
          <cd-toolbar>
            <cd-button icon="palette" label=${tr('makeOwnFrom')} ?disabled=${!this.here}
              @click=${() => makeOwn({ name: tr('ownName', { name: this.name }), background: solid('canvas'), accent: solid('accent'), palette: paletteOf(r) })}></cd-button>
          </cd-toolbar>
        </cd-section>
        <cd-section level="3" heading=${tr('palette')} help=${tr('paletteText')}>
          <cd-harvest label=${tr('paletteOf', { name: this.name })} .swatches=${r.palette.all}></cd-harvest>
        </cd-section>
        <cd-section level="3" heading=${tr('eachPart')}>
          <cd-list label=${tr('partList')}>${repeat(E.PARTS, (p) => p.id, (p) => {
            const nudged = p.roles.filter((role) => r.nudges.some((n) => n.role === role)).length;
            const mine = p.roles.filter((role) => E.ownKey(role) in parts).length;
            const about = [tr('colours', { n: p.roles.length }), nudged ? tr('madeReadable', { n: nudged }) : '', mine ? tr('changed', { n: mine }) : ''].filter(Boolean).join(' · ');
            return html`<cd-item heading=${partName(p.id)} description=${about} open data-part-id=${p.id} @open=${() => { this.flush(); this.openPart = p.id; }}
              .end=${html`<cd-harvest flat .swatches=${p.roles.map((role) => ({ hex: this.shown(role, r) }))}></cd-harvest>`}></cd-item>`;
          })}</cd-list>
        </cd-section>
        <cd-toolbar>
          <cd-button icon="download" label=${tr('export')} @click=${() => this.exportTheme()}></cd-button>
          ${changed ? html`<cd-button icon="reset" label=${tr('resetParts')} ?disabled=${!this.here} @click=${() => this.resetParts()}></cd-button>` : nothing}
        </cd-toolbar>
      </cd-stack>
      ${this.sheet(E, r)}
    </cd-card>`;
  }
}
customElements.define('cd-theme-parts', CdThemeParts);
