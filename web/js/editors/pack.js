// @ts-check
// Packs (`.candela-pack`): screens with the pictures in them, and lighting looks, in
// one file to send to somebody. The dialog that makes one (from the screen designer
// and from Lighting › Looks) and the one that adds what a pack brings. The service
// makes, signs and checks the file (docs/develop/api/packs.md); looks lose what is of
// one PC here, on the way out and again on the way in (lib/look-files.js).

import { api, LONG_TIMEOUT, reportError, storage, toast } from '../core.js';
import { html, nothing } from '../base/lit.js';
import { openDialog } from '../kit/dialog.js';
import { pickRow } from '../kit/list.js';
import { added, MAX_KEPT, same, sceneForOthers } from '../lib/look-files.js';
import { formatList, messages } from '../lib/i18n.js';
import { downloadBlob } from './components.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/help.js';
import '../kit/input.js';
import '../kit/layout.js';

/** @typedef {import('../lib/look-files.js').Library} Library */
/** @typedef {import('../lib/look-files.js').Look} Look */
/** @typedef {{ name: string, suits: 'round' | 'square' | 'tall' | 'wide', layout: any, size?: [number, number] }} Screen */

/** The words it shows, in one place for translations. */
const t = messages('shell.pack', {
  exportTitle: 'Export a pack',
  name: 'Name',
  author: 'Made by',
  authorHint: 'Your name, if you like',
  screens: 'Screens',
  lighting: 'Lighting',
  thisScreen: 'This screen',
  lightingNow: 'The lighting now',
  'for.round': 'For round screens',
  'for.square': 'For square screens',
  'for.tall': 'For tall screens',
  'for.wide': 'For wide screens',
  layers: { one: '{n} layer', other: '{n} layers' },
  leftOut: 'Whoever opens it chooses the devices and sensors for {names}.',
  sameSignature: 'Every pack from this PC has the same signature, also without a name: whoever has another pack of yours can tell it’s from you.',
  loadFailed: 'Couldn’t load what can be exported: {why}',
  export: 'Export',
  exportFailed: 'Couldn’t export the pack',
  exported: '“{name}” is exported. Signature {code}',
  cancel: 'Cancel',
  addTitle: 'Add “{name}”',
  by: 'By {author}',
  signature: 'Signature {code}',
  aboutSignature: 'About signatures',
  signatureHelp: 'Candela signs every pack it exports with a key only that PC has, so a change made to the file afterwards shows.',
  signatureHelpWho: 'Anybody can sign a pack of their own under any name. To be sure who made it, compare the signature with the one they saw when they exported it.',
  own: 'Exported on this PC',
  known: 'Signed like the pack you added from {author}',
  knownNoName: 'Signed like a pack you added before',
  new: 'The first pack with this signature',
  other: 'You added a pack from {author} with another signature. This one may be from somebody else.',
  // {by}: the name in this pack; {author}: the name the same signature had before.
  renamed: 'This pack says it is from {by}, but it has the signature of {author}.',
  none: 'This pack isn’t signed: it may have been changed.',
  changed: 'This pack was changed after it was exported, so it can’t be added.',
  missing: { one: '{n} value isn’t on this PC', other: '{n} values aren’t on this PC' },
  cantUse: 'Can’t be used: {why}',
  full: 'There is room for {n} looks. Delete some first.',
  add: 'Add',
  addFailed: 'Couldn’t add the pack',
  readFailed: 'Couldn’t open the pack',
  added: '{names} added.',
  haveAll: 'You have all of it already.',
});

/** The largest pack the service takes, in bytes. */
export const MAX_PACK = 64 << 20;
/** What a file picker offers for packs. */
export const PACK_FILES = '.candela-pack';
/** Whether a file is a pack, by its name. @param {{ name: string } | null | undefined} file */
export const isPack = (file) => !!file && /\.candela-pack$/i.test(file.name);

/** The name the last pack was made under. */
const AUTHOR = 'packs.author';
const MAX_NAME = 64;
/** The most screens, and the most looks, in one pack. */
const MOST = 16;

const layersOf = (/** @type {any} */ scene) => t('layers', { n: (scene?.layers || []).length });
/** @param {string} suits */
const shapeOf = (suits) => (['round', 'square', 'tall', 'wide'].includes(suits) ? t(/** @type {'for.round'} */ (`for.${suits}`)) : '');

/** The library as the service keeps it, for a page that hasn't one of its own. */
const serviceLibrary = {
  /** @returns {Promise<Library>} */
  async load() {
    const got = await api.get('/api/lighting/library');
    return { looks: Array.isArray(got?.looks) ? got.looks : [], palettes: Array.isArray(got?.palettes) ? got.palettes : [] };
  },
  /** @param {Library} next */
  save: (next) => api.put('/api/lighting/library', next),
};

/**
 * Makes a pack of the chosen screens and looks and downloads it.
 * @param {{ screen?: Screen, look?: boolean }} o  `screen`: the one being designed, chosen
 *   at first; `look`: the lighting that shows is chosen at first.
 */
export function exportPack({ screen, look = false }) {
  let name = screen?.name || '';
  let author = String(storage.get(AUTHOR, '') || '');
  /** @typedef {{ on: boolean, heading: string, sub: string, picture?: string, screen: Screen }} ScreenRow */
  /** @type {ScreenRow[]} */
  let screens = screen ? [{ on: true, heading: screen.name || t('thisScreen'), sub: t('thisScreen'), screen }] : [];
  /** `name` null: the pack's own. @type {{ on: boolean, name: string | null, scene: any }[]} */
  let looks = [];
  let problem = '';
  /** @type {string[]} */
  const urls = [];

  /** A picture of the layout, drawn by the service. @param {ScreenRow} row */
  async function draw(row) {
    const { layout, suits, size } = row.screen;
    try {
      const { blob } = await api.post('/api/lcd/layout/picture', { layout, suits, size }, { file: true });
      if (!dlg.open) return;
      row.picture = URL.createObjectURL(blob);
      urls.push(row.picture);
      dlg.requestUpdate();
    } catch { /* the row does without */ }
  }

  async function load() {
    try {
      const [kept, scene, library] = await Promise.all([api.get('/api/lcd/layouts'), api.get('/api/scene'), serviceLibrary.load()]);
      // The one being designed isn't listed again when it is kept as it is.
      const yours = /** @type {Screen[]} */ (kept?.yours || []).filter((x) => !(screen && x.suits === screen.suits && same(x.layout, screen.layout)));
      screens = [...screens, ...yours.map((x) => ({ on: false, heading: x.name, sub: shapeOf(x.suits), screen: { name: x.name, suits: x.suits, layout: x.layout } }))];
      looks = [
        ...(scene?.layers?.length ? [{ on: look, name: null, scene: { layers: scene.layers, reactions: scene.reactions || [] } }] : []),
        ...library.looks.map((l) => ({ on: false, name: l.name, scene: l.scene })),
      ];
    } catch (err) { problem = t('loadFailed', { why: /** @type {Error} */ (err).message }); }
    dlg.requestUpdate();
    for (const row of screens) await draw(row);
  }

  const chosen = () => ({ screens: screens.filter((s) => s.on), looks: looks.filter((l) => l.on) });
  const ready = () => { const c = chosen(); return !!name.trim() && !!(c.screens.length || c.looks.length); };

  /** @param {{ on: boolean }[]} rows */
  const most = (rows) => rows.filter((r) => r.on).length >= MOST;

  function body() {
    const own = looks.filter((l) => { if (!l.on) return false; const r = sceneForOthers(l.scene); return r.devices || r.sensors; });
    return html`<cd-stack gap="l">
      <cd-stack gap="m">
        <cd-input label=${t('name')} maxlength=${MAX_NAME} autofocus data-role="pack-name" .value=${name} @input=${(/** @type {any} */ e) => { name = e.target.value; dlg.requestUpdate(); }}></cd-input>
        <cd-input label=${t('author')} maxlength=${MAX_NAME} placeholder=${t('authorHint')} data-role="pack-author" .value=${author} @input=${(/** @type {any} */ e) => { author = e.target.value; dlg.requestUpdate(); }}></cd-input>
        ${author.trim() ? nothing : html`<cd-note data-part="pack-same-signature" text=${t('sameSignature')}></cd-note>`}
      </cd-stack>
      ${problem ? html`<cd-note tone="warn" text=${problem}></cd-note>` : nothing}
      ${screens.length ? part('screens', screens.map((s) => pickRow({
        checked: s.on, disabled: !s.on && most(screens), heading: s.heading, description: s.sub, graphic: thumb(s.picture, s.screen.suits), onChange: (v) => { s.on = v; dlg.requestUpdate(); },
      }))) : nothing}
      ${looks.length ? part('lighting', looks.map((l) => pickRow({
        checked: l.on, disabled: !l.on && most(looks), heading: l.name ?? t('lightingNow'), description: layersOf(l.scene), onChange: (v) => { l.on = v; dlg.requestUpdate(); },
      }))) : nothing}
      ${own.length ? html`<cd-note text=${t('leftOut', { names: formatList(own.map((l) => l.name ?? t('lightingNow'))) })}></cd-note>` : nothing}
    </cd-stack>`;
  }

  async function save() {
    const c = chosen();
    const called = name.trim();
    try {
      const { blob, headers } = await api.post('/api/packs/export', {
        name: called,
        author: author.trim(),
        screens: c.screens.map((s) => ({ ...s.screen, name: s.screen.name || called })),
        looks: c.looks.map((l) => ({ name: l.name ?? called, scene: sceneForOthers(l.scene).scene })),
      }, { file: true, timeout: LONG_TIMEOUT });
      storage.set(AUTHOR, author.trim());
      downloadBlob(`${fileBase(called)}.candela-pack`, blob);
      toast(t('exported', { name: called, code: headers.get('x-candela-signature') || '' }), { kind: 'ok', timeout: 8000 });
      dlg.close();
    } catch (err) { reportError(err, t('exportFailed')); }
  }

  const dlg = openDialog({
    heading: t('exportTitle'),
    size: 'm',
    body,
    footer: () => html`<cd-button label=${t('cancel')} @click=${() => dlg.close()}></cd-button>
      <cd-button data-role="pack-export" primary icon="download" label=${t('export')} ?disabled=${!ready()} @click=${(/** @type {any} */ e) => e.currentTarget.run(save)}></cd-button>`,
    onClose: () => urls.forEach((u) => URL.revokeObjectURL(u)),
  });
  load();
  return dlg;
}

/** A file's name without what a file system may refuse. @param {string} name */
const fileBase = (name) => name.replace(/[^\p{L}\p{N}]+/gu, '-').replace(/^-+|-+$/g, '').slice(0, 50) || 'candela';

/** @param {string | undefined} picture @param {string} suits */
const thumb = (picture, suits) => (picture ? html`<img src=${picture} alt="" data-suits=${suits}>` : html`<span class="pack-blank"></span>`);

/** @param {'screens' | 'lighting'} key @param {unknown[]} rows */
const part = (key, rows) => html`<section class="dlg-part" aria-label=${t(key)}><div class="dlg-part-head"><h3>${t(key)}</h3></div>
  <ul class=${key === 'screens' ? 'kit-picks pack-screens' : 'kit-picks'} data-part=${`pack-${key}`}>${rows}</ul></section>`;

/**
 * Shows what a pack holds and adds what is chosen of it.
 * @param {{ file: Blob, library?: () => Library, save?: (next: Library, done: string) => Promise<unknown>, onAdded?: (got: { screens: Screen[], looks: string[] }) => void }} o
 *   `library` and `save`: the page's own, when it shows the looks.
 * @returns {Promise<import('../kit/dialog.js').CdDialog | null>} null when it can't be read (which is told)
 */
export async function addPack({ file, library, save, onAdded }) {
  /** @type {any} */
  let pack;
  /** @type {Library} */
  let lib;
  try {
    pack = await api.post('/api/packs/read', file, { timeout: LONG_TIMEOUT });
    lib = library ? library() : await serviceLibrary.load();
  } catch (err) { reportError(err, t('readFailed')); return null; }
  const changed = pack.signature?.is === 'changed';
  /** @type {{ on: boolean, at: number, name: string, suits: string, picture?: string, missing?: number, problem?: string }[]} */
  const screens = (pack.screens || []).map((/** @type {any} */ s, /** @type {number} */ at) => ({ ...s, at, on: !s.problem && !changed }));
  /** @type {{ on: boolean, name: string, scene: any, problem?: string }[]} */
  const looks = (pack.looks || []).map((/** @type {any} */ l) => ({ ...l, scene: l.problem ? null : sceneForOthers(l.scene).scene, on: !l.problem && !changed }));

  const next = () => added(lib, { looks: looks.filter((l) => l.on).map(({ name, scene }) => ({ name, scene })), palettes: [] });
  const tooMany = () => next().library.looks.length > MAX_KEPT;
  const ready = () => !changed && [...screens, ...looks].some((x) => x.on) && !tooMany();

  /** Who made it, as far as the signature tells. */
  function maker() {
    const { is, code, author } = pack.signature || { is: 'none' };
    const by = String(pack.author || '');
    if (is === 'changed') return html`<cd-note tone="bad" text=${t('changed')}></cd-note>`;
    if (is === 'none') return html`<cd-note tone="warn" text=${t('none')}></cd-note>`;
    const says = is === 'own' ? t('own') : is === 'known' ? (author ? t('known', { author }) : t('knownNoName')) : is === 'new' ? t('new') : '';
    return html`<div class="pack-maker" data-part="pack-maker">
        ${by ? html`<span class="kit-pick-name">${t('by', { author: by })}</span>` : nothing}
        <span class="kit-pick-sub">${says ? `${says} · ` : ''}${t('signature', { code })}</span>
        <cd-help label=${t('aboutSignature')} .text=${[t('signatureHelp'), t('signatureHelpWho')]}></cd-help>
      </div>
      ${is === 'other' ? html`<cd-note tone="warn" text=${t('other', { author })}></cd-note>`
        : is === 'renamed' ? html`<cd-note tone="warn" text=${t('renamed', { by, author })}></cd-note>` : nothing}`;
  }

  const body = () => html`<cd-stack gap="l">
    <cd-stack gap="s">${maker()}</cd-stack>
    ${screens.length ? part('screens', screens.map((s) => pickRow({
      checked: s.on, disabled: changed || !!s.problem, heading: s.name, graphic: thumb(s.picture, s.suits),
      description: s.problem ? t('cantUse', { why: s.problem }) : [shapeOf(s.suits), s.missing ? t('missing', { n: s.missing }) : ''].filter(Boolean).join(' · '),
      onChange: (v) => { s.on = v; dlg.requestUpdate(); },
    }))) : nothing}
    ${looks.length ? part('lighting', looks.map((l) => pickRow({
      checked: l.on, disabled: changed || !!l.problem, heading: l.name,
      description: l.problem ? t('cantUse', { why: l.problem }) : layersOf(l.scene),
      onChange: (v) => { l.on = v; dlg.requestUpdate(); },
    }))) : nothing}
    ${tooMany() ? html`<cd-note tone="warn" text=${t('full', { n: MAX_KEPT })}></cd-note>` : nothing}
  </cd-stack>`;

  async function add() {
    try {
      // The service first, also for looks alone: it checks the pack again and remembers who signed it.
      const at = screens.filter((s) => s.on).map((s) => s.at);
      const got = await api.post(`/api/packs/add${at.length ? `?screens=${at.join(',')}` : ''}`, file, { timeout: LONG_TIMEOUT });
      const n = next();
      if (n.looks.length) await (save ? save(n.library, '') : serviceLibrary.save(n.library));
      const names = [...(got?.screens || []).map((/** @type {Screen} */ s) => s.name), ...n.looks];
      toast(names.length ? t('added', { names: formatList(names) }) : t('haveAll'), { kind: 'ok' });
      dlg.close();
      onAdded?.({ screens: got?.screens || [], looks: n.looks });
    } catch (err) { reportError(err, t('addFailed')); }
  }

  const dlg = openDialog({
    heading: t('addTitle', { name: pack.name }),
    size: 'm',
    body,
    footer: () => html`<cd-button label=${t('cancel')} @click=${() => dlg.close()}></cd-button>
      <cd-button data-role="pack-add" primary label=${t('add')} ?disabled=${!ready()} @click=${(/** @type {any} */ e) => e.currentTarget.run(add)}></cd-button>`,
  });
  return dlg;
}
