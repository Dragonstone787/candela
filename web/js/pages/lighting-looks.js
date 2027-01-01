// @ts-check
// The dialogs of the saved looks and own palettes (Lighting › Effects, Looks): the
// list, where each can be sent to someone else or deleted, and adding what a file
// brings. The files are lib/look-files.js's; the library itself, and saving it, are
// the page's (lighting-effects.js).

import { html, live, nothing } from '../base/lit.js';
import { h, toast } from '../core.js';
import { openDialog } from '../kit/dialog.js';
import { addPack, commonNames, isPack, MAX_PACK, PACK_FILES } from '../editors/pack.js';
import { shareItems } from '../editors/share.js';
import { gradientCss, paletteStops } from '../lib/color.js';
import { added, fileName, fileText, MAX_FILE, MAX_KEPT, readFile, sceneForOthers } from '../lib/look-files.js';
import { formatList, messages } from '../lib/i18n.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/file-drop.js';
import '../kit/layout.js';
import '../kit/menu.js';

/** @typedef {import('../lib/look-files.js').Library} Library */

/** The words it shows, in one place for translations. */
const t = messages('lighting.looks', {
  title: 'Looks and palettes',
  looks: 'Looks',
  palettes: 'Palettes',
  layers: { one: '{n} layer', other: '{n} layers' },
  share: 'Share {name}',
  delete: 'Delete {name}',
  deleted: '{name} is deleted.',
  none: 'Nothing saved yet.',
  add: 'Add from a file…',
  leftOut: { one: '{n} layer or reaction was for certain devices: whoever opens it chooses their own.', other: '{n} layers and reactions were for certain devices: whoever opens it chooses their own.' },
  leftOutSensors: { one: '{n} layer follows a sensor of this PC: whoever opens it chooses their own.', other: '{n} layers follow sensors of this PC: whoever opens it chooses their own.' },
  addTitle: 'Add looks and palettes',
  drop: 'Choose a file, or drop it here',
  text: 'The file’s text',
  paste: 'Or paste the file’s text here',
  inFile: 'In this file',
  notOurs: 'No looks or palettes in it.',
  sameNames: 'You have these already.',
  full: 'There is room for {n} looks and {n} palettes. Delete some first.',
  addIt: 'Add',
  cancel: 'Cancel',
  added: '{names} added.',
});

/** @param {any} p */
const swatch = (p) => h('span', { class: 'pal-swatch', 'aria-hidden': 'true', style: { background: gradientCss(paletteStops(p.stops)) } });
const layersOf = (/** @type {any} */ l) => t('layers', { n: (l.scene?.layers || []).length });

/** A look or a palette as a file, and what whoever opens it has to choose. @param {{ look?: any, palette?: any }} o */
async function shared({ look, palette }) {
  // A sensor with a common name travels under it; without the list every sensor stays here.
  const common = look ? await commonNames() : {};
  if (look) {
    const { devices, sensors } = sceneForOthers(look.scene, common);
    const notes = [devices ? t('leftOut', { n: devices }) : '', sensors ? t('leftOutSensors', { n: sensors }) : ''].filter(Boolean);
    if (notes.length) toast(notes.join(' '), { timeout: 8000 });
  }
  return { name: fileName((look || palette).name), text: fileText({ looks: look ? [look] : [], palettes: palette ? [palette] : [] }, common) };
}

/**
 * The list of saved looks and own palettes.
 * @param {{ library: () => Library, save: (next: Library, done: string) => Promise<void> }} o
 */
export function manageLooks({ library, save }) {
  /** @param {any} x @param {'looks' | 'palettes'} key */
  const row = (x, key) => {
    const look = key === 'looks';
    const items = shareItems({ file: () => shared(look ? { look: x } : { palette: x }) });
    return html`<li class="kit-pick">
      ${look ? nothing : swatch(x)}
      <span class="kit-pick-text"><span class="kit-pick-name">${x.name}</span>${look ? html`<span class="kit-pick-sub">${layersOf(x)}</span>` : nothing}</span>
      <cd-menu label=${t('share', { name: x.name })} placement="bottom-end" .items=${items}>
        <cd-button small ghost icon-only icon="upload" label=${t('share', { name: x.name })}></cd-button></cd-menu>
      <cd-button small ghost icon-only icon="trash" label=${t('delete', { name: x.name })}
        @click=${() => { const lib = library(); save({ ...lib, [key]: /** @type {any[]} */ (lib[key]).filter((y) => y !== x) }, t('deleted', { name: x.name })).then(() => dlg.requestUpdate(), () => {}); }}></cd-button>
    </li>`;
  };
  /** @param {'looks' | 'palettes'} key */
  const part = (key) => {
    const list = library()[key];
    return list.length ? html`<section class="dlg-part" aria-label=${t(key)}><div class="dlg-part-head"><h3>${t(key)}</h3></div>
      <ul class="kit-picks" data-part=${key}>${list.map((x) => row(x, key))}</ul></section>` : nothing;
  };
  const dlg = openDialog({
    heading: t('title'),
    body: () => html`<cd-stack gap="l">${part('looks')}${part('palettes')}
      ${library().looks.length || library().palettes.length ? nothing : html`<p class="help">${t('none')}</p>`}</cd-stack>`,
    footer: () => html`<cd-button icon="plus" label=${t('add')} data-role="add" @click=${() => addLooks({ library, save, onAdded: () => dlg.requestUpdate() })}></cd-button>`,
  });
  return dlg;
}

/**
 * Adds the looks and palettes of a file someone sent: chosen, dropped or pasted.
 * @param {{ library: () => Library, save: (next: Library, done: string) => Promise<void>, onAdded?: () => void }} o
 */
export function addLooks({ library, save, onAdded }) {
  let text = '';
  /** What the text holds; null for a text without looks. @type {Library | null} */
  let file = null;
  const read = (/** @type {string} */ next) => { text = next; file = next.trim() ? readFile(next) : null; dlg.requestUpdate(); };
  const next = () => (file ? added(library(), file) : null);

  /** @param {HTMLElement & { files: File[] }} drop */
  async function opened(drop) {
    const f = drop.files[0];
    if (!f) return;
    if (!isPack(f)) { read(f.size > MAX_FILE ? '?' : await f.text()); return; }
    // A pack has a dialog of its own, in place of this one.
    drop.files = [];
    if (await addPack({ file: f, library, save, onAdded })) dlg.close();
  }

  const found = () => {
    if (!text.trim()) return nothing;
    if (!file) return html`<cd-note tone="bad" text=${t('notOurs')}></cd-note>`;
    const n = /** @type {ReturnType<typeof added>} */ (next());
    return html`<section class="dlg-part" aria-label=${t('inFile')}>
        <ul class="kit-picks" data-part="found">
          ${file.looks.map((l) => html`<li class="kit-pick"><span class="kit-pick-text"><span class="kit-pick-name">${l.name}</span><span class="kit-pick-sub">${layersOf(l)}</span></span></li>`)}
          ${file.palettes.map((p) => html`<li class="kit-pick">${swatch(p)}<span class="kit-pick-text"><span class="kit-pick-name">${p.name}</span></span></li>`)}
        </ul></section>
      ${!n.looks.length && !n.palettes.length ? html`<cd-note text=${t('sameNames')}></cd-note>` : nothing}
      ${tooMany(n.library) ? html`<cd-note tone="warn" text=${t('full', { n: MAX_KEPT })}></cd-note>` : nothing}`;
  };
  const tooMany = (/** @type {Library} */ lib) => lib.looks.length > MAX_KEPT || lib.palettes.length > MAX_KEPT;
  const ready = () => { const n = next(); return !!n && !!(n.looks.length || n.palettes.length) && !tooMany(n.library); };

  async function add() {
    const n = next();
    if (!n) return;
    try { await save(n.library, t('added', { names: formatList([...n.looks, ...n.palettes]) })); } catch { return; }
    dlg.close();
    onAdded?.();
  }
  const dlg = openDialog({
    heading: t('addTitle'),
    size: 'm',
    body: () => html`<cd-stack gap="l">
      <cd-file-drop label=${t('drop')} accept=${`${PACK_FILES},.json,application/json`} max-size=${MAX_PACK}
        @change=${(/** @type {any} */ e) => opened(e.target)}></cd-file-drop>
      <textarea autofocus class="share-text" rows="4" spellcheck="false" aria-label=${t('text')} placeholder=${t('paste')}
        .value=${live(text)} @input=${(/** @type {any} */ e) => read(e.target.value)}></textarea>
      <cd-stack aria-live="polite">${found()}</cd-stack>
    </cd-stack>`,
    footer: () => html`<cd-button label=${t('cancel')} @click=${() => dlg.close()}></cd-button>
      <cd-button data-role="save" primary label=${t('addIt')} ?disabled=${!ready()} @click=${(/** @type {any} */ e) => e.currentTarget.run(add)}></cd-button>`,
  });
  return dlg;
}
