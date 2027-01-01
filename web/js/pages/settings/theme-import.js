// @ts-check
// Settings → Appearance → Get more themes (docs/develop/themes.md):
// VS Code colour themes from a file (a theme's .json or an extension package,
// .vsix) or from Open VSX. The service reads, checks and keeps them
// (docs/develop/api/themes.md, "Importing" and "Open VSX"). The page sends the file, shows what
// the service found, and sends the user's pick. Nothing goes to open-vsx.org
// unless the user searches or installs, and then it goes from the service: the
// page itself never contacts anything but Candela.

import { CdElement } from '../../base/element.js';
import { html, nothing, repeat } from '../../base/lit.js';
import { api, LONG_TIMEOUT } from '../../lib/api.js';
import { enc } from '../../lib/util.js';
import { openDialog } from '../../kit/dialog.js';
import { toast } from '../../kit/toast.js';
import '../../kit/card.js';
import '../../kit/layout.js';
import '../../kit/file-drop.js';
import '../../kit/input.js';
import '../../kit/button.js';
import '../../kit/list.js';
import '../../kit/display.js';
import '../../kit/theme-card.js';
import { appearance, changeAppearance, engine, loadThemes, shownKind, themeList } from '../../theme/appearance.js';
import { formatNumber, messages } from '../../lib/i18n.js';
import { serviceNote } from '../../lib/service-notes.js';

/** @typedef {import('../../theme/appearance.js').Appearance} Appearance */
/** @typedef {import('../../theme/appearance.js').ThemeInfo} ThemeInfo */

/**
 * A theme the service found in a file, as it describes it; `pair` is the place
 * of its other half (the dark one of a light theme).
 * @typedef {{ index: number, name: string, type: string, colors: Record<string, string>, palette?: import('../../theme/engine.js').PaletteEntry[], pair?: number }} Found
 */
/**
 * What the service read: nothing is kept until the user picks (`import` names it).
 * @typedef {{ import: string, themes: Found[], skipped?: { file: string, why: string }[], notes?: string[] }} Staged
 */
/**
 * An extension on Open VSX, as the service's search gives it.
 * @typedef {{ namespace: string, name: string, display_name?: string, description?: string, version: string, licence?: string, downloads?: number }} Extension
 */

/**
 * The largest file the page sends: 20 MB as the zone counts them (it shows sizes
 * in thousands), a little under the 20 MiB the service reads (docs/develop/api/themes.md, "Importing").
 */
const MAX_FILE = 20_000_000;
/** An install downloads up to 20 MB in at most 2 minutes, then reads the package. */
const INSTALL_TIMEOUT = 150000;
/** The words it shows, in one place for translations. */
const tr = messages('settings.theme-import', {
  more: 'Get more themes',
  fromFile: 'From a file',
  openFile: 'Open a theme file',
  openFileHelp: 'A VS Code colour theme: its .json file, or the extension package (.vsix).',
  reading: 'Reading {file}…',
  fromOpenVsx: 'From Open VSX',
  privacy: 'Searching sends the words you type to open-vsx.org, and only when you search. Candela installs only themes under an open licence, checks each download against the checksum Open VSX publishes, and keeps only the colours: nothing in a package is run.',
  searchOpenVsx: 'Search Open VSX',
  searchPlaceholder: 'Search Open VSX: Nord, Solarized…',
  search: 'Search',
  searching: 'Searching…',
  searchFailed: 'The search didn’t work.',
  nothingFound: 'Nothing found',
  noMatch: 'No colour theme under an open licence matches “{words}”.',
  onOpenVsx: 'Themes on Open VSX',
  closed: { one: '{n} more has no open licence, so Candela can’t install it.', other: '{n} more have no open licence, so Candela can’t install them.' },
  downloads: { one: '{count} download', other: '{count} downloads' },
  bundled: 'Comes with Candela',
  had: 'Added',
  install: 'Install',
  installing: 'Installing…',
  addOne: 'Add “{name}”?',
  themesIn: 'Themes in “{from}”',
  pickText: 'Pick the ones to add. A light and a dark theme that go together are added as a pair.',
  unreadable: { one: 'A theme in it can’t be read.', other: '{n} themes in it can’t be read.' },
  toAdd: 'Themes to add',
  goesWith: 'Goes with {name}',
  cancel: 'Cancel',
  add: 'Add',
  addSome: { one: 'Add {n} theme', other: 'Add {n} themes' },
  added: 'Added {names}. {then}',
  addedNotShown: 'Added {names}, but it can’t be shown: {why}',
  nowShowing: 'Now showing {name}.',
  showsLightHours: '{name} shows in the light hours.',
  showsDarkHours: '{name} shows in the dark hours.',
  showsSystemLight: '{name} shows when the system is light.',
  showsSystemDark: '{name} shows when the system is dark.',
  notSaved: 'Not saved: {why}',
  noneUsable: 'No theme in {from} can be used.',
  notAdded: 'Not added: {why}',
  empty: '{file} is empty.',
  cantRead: 'Can’t read {file}: {why}',
  cantInstall: 'Can’t install {name}: {why}',
  someThemes: '{n} themes',
  and: '{list} and {last}',
  kindLight: 'Light',
  kindDark: 'Dark',
  kindHc: 'High contrast, dark',
  kindHcLight: 'High contrast, light',
});

/** A theme's kind, as its card in the pick says it. */
const KIND = { light: tr('kindLight'), dark: tr('kindDark'), hc: tr('kindHc'), hcLight: tr('kindHcLight') };

/** Whether a theme's type is dark (or high contrast on dark). @param {string} type */
const isDark = (type) => type === 'dark' || type === 'hc';

/** Names as a sentence says them: "A", "A and B", "A, B and C", or "5 themes". @param {string[]} names */
function listOf(names) {
  if (names.length > 3) return tr('someThemes', { n: names.length });
  return names.length < 2 ? names.join('') : tr('and', { list: names.slice(0, -1).join(', '), last: names.at(-1) });
}

/** The themes with each light and dark pair side by side, light first. @param {Found[]} themes */
function paired(themes) {
  /** @type {Found[]} */
  const out = [];
  const placed = new Set();
  for (const t of themes) {
    if (placed.has(t.index)) continue;
    const other = t.pair === undefined ? undefined : themes.find((x) => x.index === t.pair && !placed.has(x.index));
    for (const x of other ? (isDark(t.type) ? [other, t] : [t, other]) : [t]) {
      out.push(x);
      placed.add(x.index);
    }
  }
  return out;
}

/**
 * Asks which themes of an import to add, each shown as a theme card. Ticking one
 * of a light and dark pair ticks the other too. Resolves with the places picked,
 * or null.
 * @param {Staged} staged @param {string} from the file's or the extension's name
 * @returns {Promise<number[] | null>}
 */
function pickDialog(staged, from) {
  return new Promise((resolve) => {
    const themes = paired(staged.themes);
    const byIndex = new Map(staged.themes.map((t) => [t.index, t]));
    const picked = new Set(themes.length <= 2 ? themes.map((t) => t.index) : []);
    /** The miniatures, from the engine. @type {Map<number, Record<string, string>>} */
    const roles = new Map();
    /** @type {number[] | null} */
    let answer = null;
    const skipped = staged.skipped || [];
    const one = themes.length === 1;
    /** @param {Found} t @param {boolean} on */
    const tick = (t, on) => {
      if (!on) picked.delete(t.index);
      else {
        picked.add(t.index);
        if (t.pair !== undefined) picked.add(t.pair);
      }
      d.requestUpdate();
    };
    const d = openDialog({
      heading: one ? tr('addOne', { name: themes[0].name }) : tr('themesIn', { from }),
      wide: !one,
      body: () => html`<cd-stack>
        ${one ? nothing : html`<cd-prose><p>${tr('pickText')}</p></cd-prose>`}
        ${(staged.notes || []).map((n) => html`<cd-note text=${serviceNote(n)}></cd-note>`)}
        ${skipped.length ? html`<cd-note tone="warn" heading=${tr('unreadable', { n: skipped.length })}
          text=${`${skipped.map((s) => `${s.file}: ${serviceNote(s.why)}`).join('. ')}.`}></cd-note>` : nothing}
        <cd-grid min="168px" gap="s" role="group" aria-label=${tr('toAdd')}>
          ${repeat(themes, (t) => t.index, (t) => html`<cd-theme-card multiple value=${String(t.index)} heading=${t.name}
            tag=${KIND[/** @type {keyof typeof KIND} */ (t.type)] || ''} note=${t.pair === undefined ? '' : tr('goesWith', { name: byIndex.get(t.pair)?.name ?? '' })}
            ?checked=${picked.has(t.index)} .roles=${roles.get(t.index) || null}
            @change=${(/** @type {Event} */ e) => tick(t, /** @type {any} */ (e.target).checked)}></cd-theme-card>`)}
        </cd-grid>
      </cd-stack>`,
      footer: () => html`<cd-button label=${tr('cancel')} @click=${() => d.tryClose()}></cd-button>
        <cd-button primary label=${one || !picked.size ? tr('add') : tr('addSome', { n: picked.size })} ?disabled=${!picked.size}
          @click=${() => { answer = [...picked].sort((x, y) => x - y); d.close(); }}></cd-button>`,
      onClose: () => resolve(answer),
    });
    engine().then((E) => {
      for (const t of staged.themes) {
        try {
          roles.set(t.index, E.resolve(t).roles);
        } catch {
          // Its card stays an empty frame.
        }
      }
      d.requestUpdate();
    });
  });
}

/**
 * Shows the themes just added: the first light one becomes the theme for light,
 * the first dark one the theme for dark. In the Light or Dark mode, when only the
 * other kind was added, the mode follows it so that it shows. Undo goes back to
 * the look before; the themes stay.
 * @param {{ id: string, name: string, type: string }[]} added
 */
export async function showAdded(added) {
  const a = appearance.peek();
  if (!a || !added.length) return;
  const light = added.find((t) => !isDark(t.type));
  const dark = added.find((t) => isDark(t.type));
  /** @type {Partial<Appearance>} */
  const patch = {};
  if (light) patch.light = light.id;
  if (dark) patch.dark = dark.id;
  if ((a.mode === 'light' || a.mode === 'dark') && !(a.mode === 'light' ? light : dark)) patch.mode = light ? 'light' : 'dark';
  const before = { mode: a.mode, light: a.light, dark: a.dark };
  const names = listOf(added.map((t) => t.name));
  try {
    await changeAppearance(patch);
  } catch (e) {
    toast(tr('addedNotShown', { names, why: e?.message || e }), { kind: 'warn' });
    return;
  }
  const kind = shownKind.peek();
  const showing = kind === 'light' ? light : dark;
  const later = /** @type {{ name: string }} */ (light || dark);
  const when = a.mode === 'time' ? (light ? 'showsLightHours' : 'showsDarkHours') : light ? 'showsSystemLight' : 'showsSystemDark';
  toast(tr('added', { names, then: showing ? tr('nowShowing', { name: showing.name }) : tr(when, { name: later.name }) }), {
    kind: 'ok',
    undo: () => { changeAppearance(before).catch((e) => toast(tr('notSaved', { why: e?.message || e }), { kind: 'error' })); },
  });
}

/**
 * What the service read: one theme with nothing to tell is added at once;
 * otherwise the user picks. The themes picked are kept and shown.
 * @param {Staged} staged @param {string} from the file's or the extension's name
 */
export async function take(staged, from) {
  const themes = Array.isArray(staged?.themes) ? staged.themes : [];
  if (!themes.length) {
    toast(tr('noneUsable', { from }), { kind: 'error' });
    return;
  }
  const plain = themes.length === 1 && !staged.skipped?.length && !staged.notes?.length;
  const pick = plain ? [themes[0].index] : await pickDialog(staged, from);
  if (!pick?.length) return;
  /** @type {string[]} */
  let ids;
  try {
    ({ ids } = await api.post(`/api/themes/import/${enc(staged.import)}`, { pick }));
  } catch (e) {
    toast(tr('notAdded', { why: e?.message || e }), { kind: 'error' });
    return;
  }
  await loadThemes().catch(() => {});
  const added = pick.flatMap((i, k) => {
    const t = themes.find((x) => x.index === i);
    return t && ids[k] ? [{ id: ids[k], name: t.name, type: t.type }] : [];
  });
  await showAdded(added);
}

/** The extensions the themes Candela has came from, by "namespace.name": "bundled" or "user". @param {ThemeInfo[]} themes */
function sources(themes) {
  /** @type {Map<string, string>} */
  const out = new Map();
  for (const t of themes) {
    const s = /** @type {{ source?: { publisher?: string, extension?: string } }} */ (t).source;
    if (s?.publisher && s.extension && t.origin !== 'builtin') out.set(`${s.publisher}.${s.extension}`.toLowerCase(), t.origin);
  }
  return out;
}

/**
 * The "Get more themes" card. `here`: whether this screen may add themes (only
 * the PC Candela runs on).
 */
export class CdThemeImport extends CdElement {
  static properties = {
    here: { attribute: false },
    reading: { state: true },
    query: { state: true },
    searched: { state: true },
    searching: { state: true },
    results: { state: true },
    closed: { state: true },
    failed: { state: true },
    installing: { state: true },
  };

  constructor() {
    super();
    this.here = true;
    /** The name of a file the service is reading. */
    this.reading = '';
    /** The words in the search field, and those of the last search. */
    this.query = '';
    this.searched = '';
    this.searching = false;
    /** What the last search found; null before any. @type {Extension[] | null} */
    this.results = null;
    /** How many more the last search found that have no open licence. */
    this.closed = 0;
    /** Why the last search failed. @type {string | null} */
    this.failed = null;
    /** The extension being installed ("namespace.name"). */
    this.installing = '';
  }

  /* ─── A file ─── */

  /** A file the user brought: the service reads it, then the user picks. @param {File | undefined} file */
  async read(file) {
    if (!file || !this.here || this.reading || this.installing) return;
    try {
      if (!file.size) {
        toast(tr('empty', { file: file.name }), { kind: 'error' });
        return;
      }
      this.reading = file.name;
      /** @type {Staged} */
      let staged;
      try {
        staged = await api.post(`/api/themes/import?name=${enc(file.name)}`, file, { timeout: LONG_TIMEOUT });
      } catch (e) {
        toast(tr('cantRead', { file: file.name, why: e?.message || e }), { kind: 'error' });
        return;
      } finally {
        this.reading = '';
      }
      await take(staged, file.name);
    } finally {
      // The zone lists the file it took until then.
      const drop = /** @type {import('../../kit/file-drop.js').CdFileDrop | null} */ (this.querySelector('cd-file-drop'));
      if (drop) drop.files = [];
    }
  }

  /** Opens the system's file chooser for a theme file (the page's "Add theme"). */
  openFile() {
    /** @type {HTMLInputElement | null} */ (this.querySelector('cd-file-drop .kit-drop-input'))?.click();
  }

  /** Brings the Open VSX search into view and puts the focus in it (the page's "Add theme"). */
  focusSearch() {
    const field = /** @type {HTMLElement | null} */ (this.querySelector('cd-input[type="search"]'));
    field?.scrollIntoView({ block: 'center' });
    field?.focus();
  }

  /* ─── Open VSX ─── */

  async search() {
    const q = this.query.trim();
    if (!q || !this.here || this.searching) return;
    this.searching = true;
    this.failed = null;
    try {
      const r = await api.get(`/api/themes/openvsx/search?q=${enc(q)}`, { timeout: LONG_TIMEOUT });
      this.results = Array.isArray(r?.extensions) ? r.extensions : [];
      this.closed = Number.isInteger(r?.closed) && r.closed > 0 ? r.closed : 0;
      this.searched = q;
    } catch (e) {
      this.failed = e?.message || String(e);
    } finally {
      this.searching = false;
    }
  }

  /** @param {Extension} x */
  async install(x) {
    if (!this.here || this.installing || this.reading) return;
    const name = x.display_name || x.name;
    this.installing = `${x.namespace}.${x.name}`;
    /** @type {Staged} */
    let staged;
    try {
      staged = await api.post('/api/themes/openvsx/install', { namespace: x.namespace, name: x.name, version: x.version }, { timeout: INSTALL_TIMEOUT });
    } catch (e) {
      toast(tr('cantInstall', { name, why: e?.message || e }), { kind: 'error' });
      return;
    } finally {
      this.installing = '';
    }
    await take(staged, name);
  }

  found() {
    if (this.failed) return html`<cd-note tone="bad" heading=${tr('searchFailed')} text=${this.failed}></cd-note>`;
    if (!this.results) return nothing;
    // Themes left out for their licence are said, so that a well-known one doesn't just seem missing.
    const closed = this.closed ? html`<p class="theme-closed">${tr('closed', { n: this.closed })}</p>` : nothing;
    if (!this.results.length) {
      return html`<cd-empty heading=${tr('nothingFound')} text=${tr('noMatch', { words: this.searched })}></cd-empty>${closed}`;
    }
    const have = sources(themeList.value?.themes || []);
    const busy = !!this.installing || !!this.reading;
    return html`<cd-list label=${tr('onOpenVsx')}>${repeat(this.results, (x) => `${x.namespace}.${x.name}`, (x) => {
      const key = `${x.namespace}.${x.name}`;
      const had = have.get(key.toLowerCase());
      const about = [x.namespace, x.licence, typeof x.downloads === 'number' ? tr('downloads', { n: x.downloads, count: formatNumber(x.downloads) }) : ''];
      return html`<cd-item heading=${x.display_name || x.name} description=${x.description || ''} status=${about.filter(Boolean).join(' · ')}
        .end=${html`${had ? html`<cd-badge tone="ok">${had === 'bundled' ? tr('bundled') : tr('had')}</cd-badge>` : nothing}<cd-button small
          label=${tr('install')} busy-label=${tr('installing')} ?busy=${this.installing === key} ?disabled=${!this.here || (busy && this.installing !== key)}
          @click=${() => this.install(x)}></cd-button>`}></cd-item>`;
    })}</cd-list>${closed}`;
  }

  render() {
    const busy = !!this.installing || !!this.reading;
    return html`<cd-card level="3" data-part="card" heading=${tr('more')}>
      <cd-stack gap="l">
        <cd-section level="3" heading=${tr('fromFile')}>
          <cd-file-drop label=${tr('openFile')} help=${tr('openFileHelp')}
            accept=".json,.jsonc,.vsix" max-size=${MAX_FILE} status=${this.reading ? tr('reading', { file: this.reading }) : ''} ?disabled=${!this.here || busy}
            @change=${(/** @type {Event} */ e) => this.read(/** @type {import('../../kit/file-drop.js').CdFileDrop} */ (e.target).files[0])}></cd-file-drop>
        </cd-section>
        <cd-section level="3" heading=${tr('fromOpenVsx')} description=${tr('privacy')}>
          <cd-toolbar>
            <cd-input grow type="search" hide-label label=${tr('searchOpenVsx')} placeholder=${tr('searchPlaceholder')} .value=${this.query} ?disabled=${!this.here}
              @input=${(/** @type {Event} */ e) => { this.query = /** @type {any} */ (e.target).value ?? ''; }}
              @keydown=${(/** @type {KeyboardEvent} */ e) => { if (e.key === 'Enter') this.search(); }}></cd-input>
            <cd-button icon="search" label=${tr('search')} busy-label=${tr('searching')} ?busy=${this.searching} ?disabled=${!this.here || !this.query.trim()}
              @click=${() => this.search()}></cd-button>
          </cd-toolbar>
          ${this.found()}
        </cd-section>
      </cd-stack>
    </cd-card>`;
  }
}
customElements.define('cd-theme-import', CdThemeImport);
