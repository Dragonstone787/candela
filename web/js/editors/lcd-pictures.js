// Pictures on LCD dashboards: the picture behind a dashboard and picture
// elements, chosen from the pictures Candela keeps or the cover of the song
// playing, with a dialog that also uploads and deletes pictures.

import { clone, enc, isObj, num } from '../lib/util.js';
import { listText } from '../lib/format.js';
import { builtInOf } from '../lib/reading-names.js';
import {
  ALBUM_ART, addPicture, convertSize, fmtSize, isPicture, nameOf, PLACES, pictureText, placeOf, setBackground, uploadPlan,
} from '../lib/lcd-pictures.js';
import { api, apiMaybe, btn, fill, h, icon, iconBtn, LONG_TIMEOUT, reportError, toast } from '../core.js';
import { html, nothing } from '../base/lit.js';
import { openDialog } from '../kit/dialog.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/file-drop.js';
import '../kit/help.js';
import '../kit/layout.js';
import { confirmDialog, fader, segmented, selectInput } from '../ui.js';
import { onThisPc } from '../shell.js';
import { messages } from '../lib/i18n.js';
import { keyed } from '../lib/page-key.js';

const tr = messages('screens.pictures', {
  'fit.cover': 'Fill',
  'fit.coverTitle': 'Fills the space; edges of the picture may be cut off',
  'fit.contain': 'Whole',
  'fit.containTitle': 'Shows the whole picture, with bars where it doesn’t fill the space',
  'fit.stretch': 'Stretch',
  'fit.stretchTitle': 'Stretches the picture to the space',
  songCover: 'Song cover',
  cantOpen: 'The browser can’t open that picture.',
  cantConvert: 'The browser couldn’t turn the picture into a PNG.',
  notPicture: 'That file is not a picture. Candela takes PNG, JPEG and GIF; other pictures the browser opens are sent as PNG. Videos are not supported.',
  noAnswer: 'The Candela service didn\'t answer within {s} s.',
  cantReach: 'Can\'t reach the Candela service.',
  tooLarge: 'The picture is too large: at most 16 MB.',
  answered: 'The service answered {status}',
  choose: 'Choose a picture',
  deleteOne: 'Delete {name}',
  loadFailed: 'Couldn\'t load the pictures: {message}',
  deleteAsk: 'Delete “{name}”?',
  deleteWhy: 'It is deleted from this PC.',
  deleted: 'Deleted “{name}”',
  deleteFailed: 'Couldn’t delete the picture',
  added: 'Added “{name}”',
  'limit.size': 'Big pictures are made smaller: photos to {still} pixels on the long side, animations to {moving}.',
  'limit.gif': 'Animated GIFs play on the screen. Other pictures are sent as a still PNG.',
  'limit.kept': 'Candela keeps at most {n} pictures, {size}.',
  uploading: 'Uploading {file}…',
  upload: 'Upload a picture, or drop it here',
  uploadHelp: 'PNG, JPEG or GIF, up to 16 MB',
  onlyHere: 'Only on the PC Candela runs on',
  needsNewer: 'Pictures need a newer version of the Candela service.',
  pictures: 'Pictures',
  nowSong: 'Now: {song}',
  ofSong: 'Of the song playing',
  aboutKept: 'About kept pictures',
  cancel: 'Cancel',
  theScreen: 'the screen',
  add: 'Add a picture',
  addTo: 'Add a picture to {name}',
  help: 'Pictures draw under the values. Animated GIFs play at their own speed, as smoothly as the frame rate above allows. To place one exactly, move it in Design above.',
  gone: 'A picture that was deleted',
  missing: 'Missing',
  picture: 'Picture',
  nowPlaying: 'Now: {song}',
  ofSongWhile: 'Of the song playing, while a player shares one',
  nothingDrawn: 'Nothing is drawn in its place',
  chooseOne: 'Choose a picture…',
  behind: 'A picture behind {name}',
  background: 'Background',
  aColour: 'A colour',
  aGradient: 'A gradient',
  fromLayout: 'From the layout',
  backgroundFit: 'How the background picture fits',
  backgroundDim: 'Darken the background picture',
  change: 'Change…',
  removeBackground: 'Take the background picture away',
  removeBackgroundTitle: 'Take the picture away: the layout’s own background comes back',
  fit: 'Fit',
  darken: 'Darken',
  asLayout: 'As the layout says',
  whereLabel: 'Where picture {n} sits',
  fitLabel: 'How picture {n} fits',
  opacityLabel: 'Opacity of picture {n}',
  pictureOn: 'Picture {n} on {name}',
  pictureNo: 'Picture {n}',
  remove: 'Remove picture {n}',
  place: 'Place',
  opacity: 'Opacity',
  usedBy: { one: '{n} screen shows it ({list}). It shows nothing in its place until you choose another picture.', other: '{n} screens show it ({list}). They show nothing in its place until you choose another picture.' },
  usedByLayouts: { one: 'My layouts: {list} draws it and loses it for good.', other: 'My layouts: {list} draw it and lose it for good.' },
  kept: { one: '{n} picture kept, {size}', other: '{n} pictures kept, {size}' },
});

const FITS = [
  { value: 'cover', get label() { return tr('fit.cover'); }, get title() { return tr('fit.coverTitle'); } },
  { value: 'contain', get label() { return tr('fit.contain'); }, get title() { return tr('fit.containTitle'); } },
  { value: 'stretch', get label() { return tr('fit.stretch'); }, get title() { return tr('fit.stretchTitle'); } },
];
const artName = () => tr('songCover');
const fileUrl = (id) => `/api/lcd/pictures/${enc(id)}`;

/** The kept pictures (`GET /api/lcd/pictures`), loaded once and after every change. */
let listing = null;
function loadPictures(force = false) {
  if (!listing || force) {
    listing = apiMaybe('/api/lcd/pictures').catch((e) => { listing = null; throw e; });
  }
  return listing;
}

/** A small picture of a kept picture, or a note for the song's cover. */
function thumb(id, cls) {
  if (id === ALBUM_ART) return h('span', { class: ['pic-thumb', 'art', cls], 'aria-hidden': 'true' }, icon('music'));
  const wrap = h('span', { class: ['pic-thumb', cls], 'aria-hidden': 'true' });
  const img = h('img', { src: keyed(fileUrl(id)), alt: '', loading: 'lazy', decoding: 'async', draggable: 'false' });
  img.onerror = () => { wrap.classList.add('missing'); fill(wrap, icon('image')); };
  wrap.append(img);
  return wrap;
}

/**
 * A button that shows which picture `id` is: a small thumbnail and the file's
 * name ("Song cover" for the song's, "Missing" once deleted), or `empty` without one.
 * @param {{ id?: string | null, empty: string, onClick: () => void }} o
 */
export function pictureButton({ id, empty, onClick }) {
  const name = h('span', { class: 'pic-btn-name' }, id ? (id === ALBUM_ART ? artName() : tr('picture')) : empty);
  const b = h('button', { type: 'button', class: 'btn sm pic-btn', onclick: onClick },
    id ? thumb(id, 'small') : icon('image'), name);
  if (id && id !== ALBUM_ART) {
    loadPictures().then((r) => {
      const p = (Array.isArray(r?.pictures) ? r.pictures : []).find((x) => x?.id === id);
      name.textContent = p?.name || tr('missing');
      b.title = name.textContent;
    }).catch(() => {});
  }
  return b;
}

/** Opens a picture the browser reads (WebP, BMP, SVG…) and draws it as a PNG. */
async function toPng(file) {
  let source, width, height;
  try {
    source = await createImageBitmap(file);
    width = source.width;
    height = source.height;
  } catch {
    // SVG and a few others only open as an <img>.
    const url = URL.createObjectURL(file);
    try {
      source = await new Promise((resolve, reject) => {
        const im = new Image();
        im.onload = () => resolve(im);
        im.onerror = () => reject(new Error(tr('cantOpen')));
        im.src = url;
      });
      width = source.naturalWidth || 512;
      height = source.naturalHeight || 512;
    } finally { URL.revokeObjectURL(url); }
  }
  const [w, hh] = convertSize(width, height);
  const canvas = h('canvas', { width: w, height: hh });
  canvas.getContext('2d').drawImage(source, 0, 0, w, hh);
  source.close?.();
  return new Promise((resolve, reject) => canvas.toBlob((b) => (b ? resolve(b) : reject(new Error(tr('cantConvert')))), 'image/png'));
}

/** Sends a picture to keep (from this PC only); the kept picture's details. */
async function upload(file) {
  const plan = uploadPlan(file);
  if (plan === 'refuse') throw new Error(tr('notPicture'));
  const body = plan === 'send' ? file : await toPng(file);
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), LONG_TIMEOUT);
  let res, text;
  try {
    res = await fetch(`/api/lcd/pictures?name=${enc(nameOf(file.name))}`, {
      method: 'POST', body, cache: 'no-store', headers: { 'Content-Type': 'application/octet-stream' }, signal: ctrl.signal,
    });
    text = await res.text();
  } catch {
    throw new Error(ctrl.signal.aborted ? tr('noAnswer', { s: LONG_TIMEOUT / 1000 }) : tr('cantReach'));
  } finally { clearTimeout(timer); }
  let data = null;
  try { data = text ? JSON.parse(text) : null; } catch { /* not JSON */ }
  if (res.status === 413 && !(isObj(data) && data.error)) throw new Error(tr('tooLarge'));
  if (!res.ok) throw new Error((isObj(data) && data.error) || tr('answered', { status: res.status }));
  loadPictures(true).catch(() => {});
  return data;
}

/**
 * What people call the screens `ids`: the device each belongs to, else its own name.
 * One that isn't here now stays its id. @param {string[]} ids
 */
async function screenNames(ids) {
  const list = await apiMaybe('/api/lcds').catch(() => null);
  const all = Array.isArray(list) ? list : [];
  return ids.map((id) => {
    const l = all.find((/** @type {any} */ x) => x?.id === id);
    return String(l?.device?.name || l?.name || id);
  });
}

/**
 * The dialog to choose a picture: the song's cover and the kept pictures, newest
 * first. Pictures can be uploaded (also by dropping a file) and deleted on the PC
 * Candela runs on. `onPick` gets the chosen picture's id, or `media.art`, and its name.
 */
export function choosePicture({ title = tr('choose'), current = null, song = '', onPick }) {
  const here = onThisPc();
  /** `GET /api/lcd/pictures`; undefined until it answered, null from a service without pictures. @type {any} */
  let kept;
  let error = '';
  let sending = '';
  const pick = (/** @type {string} */ id, /** @type {string} */ name) => { dlg.close(); onPick(id, name); };
  /** Each picture's thumbnail, made once. @type {Map<string, HTMLElement>} */
  const thumbs = new Map();
  const picture = (/** @type {string} */ id) => {
    if (!thumbs.has(id)) thumbs.set(id, thumb(id));
    return thumbs.get(id);
  };

  /** @param {string} id @param {string} name @param {string} meta @param {any} [info] */
  function tile(id, name, meta, info = null) {
    const chosen = id === current;
    return html`<div class="pic-tile" role="listitem">
      <button type="button" class="pic-pick-btn" aria-current=${chosen ? 'true' : nothing} title=${name} @click=${() => pick(id, name)}>
        <span class="pic-art">${picture(id)}${chosen ? html`<span class="pic-check">${icon('check')}</span>` : nothing}</span>
        <span class="pic-name">${name}</span><span class="pic-meta">${meta}</span></button>
      ${info && here ? html`<cd-button class="pic-del" small icon-only icon="trash" label=${tr('deleteOne', { name })} @click=${() => remove(info)}></cd-button>` : nothing}</div>`;
  }

  async function load(force = false) {
    try { kept = await loadPictures(force); } catch (e) { error = tr('loadFailed', { message: e.message }); }
    dlg.requestUpdate();
  }

  async function remove(p) {
    let usedBy = Array.isArray(p.used_by) ? p.used_by : [];
    if (usedBy.length) usedBy = await screenNames(usedBy);
    const layouts = Array.isArray(p.used_by_layouts) ? p.used_by_layouts : [];
    const said = [
      usedBy.length ? tr('usedBy', { n: usedBy.length, list: listText(usedBy) }) : '',
      layouts.length ? tr('usedByLayouts', { n: layouts.length, list: listText(layouts) }) : '',
    ].filter(Boolean);
    const ok = await confirmDialog({
      title: tr('deleteAsk', { name: p.name }),
      message: said.length ? said.join(' ') : tr('deleteWhy'),
    });
    if (!ok) return;
    try {
      await api.del(fileUrl(p.id));
      toast(tr('deleted', { name: p.name }), { kind: 'ok', timeout: 1800 });
    } catch (e) { reportError(e, tr('deleteFailed')); }
    load(true);
  }

  async function take(f) {
    if (!f || !here || sending) return;
    error = '';
    sending = f.name;
    dlg.requestUpdate();
    try {
      const info = await upload(f);
      toast(tr('added', { name: info?.name || nameOf(f.name) }), { kind: 'ok', timeout: 1800 });
      if (info?.id) pick(info.id); else load(true);
    } catch (e) { error = e.message; }
    sending = '';
    const drop = dlg.querySelector('cd-file-drop');
    if (drop) /** @type {any} */ (drop).files = [];
    dlg.requestUpdate();
  }

  const pictures = () => (Array.isArray(kept?.pictures) ? kept.pictures : []);
  function limits() {
    const lim = isObj(kept?.limits) ? kept.limits : {};
    return [tr('limit.size', { still: num(lim.still_side, 2560), moving: num(lim.animation_side, 800) }),
      tr('limit.gif'),
      ...(lim.max_pictures ? [tr('limit.kept', { n: lim.max_pictures, size: fmtSize(lim.max_stored) })] : [])];
  }
  const dlg = openDialog({
    heading: title,
    size: 'm',
    tall: true,
    body: () => html`<cd-stack gap="l">
      <cd-file-drop ?autofocus=${here} label=${sending ? tr('uploading', { file: sending }) : tr('upload')} accept="image/*" ?disabled=${!here || !!sending}
        help=${here ? tr('uploadHelp') : tr('onlyHere')} @change=${(/** @type {any} */ e) => take(e.target.files[0])}></cd-file-drop>
      <div role="alert">${error ? html`<cd-note tone="bad" text=${error}></cd-note>` : nothing}</div>
      ${kept === null ? html`<cd-note text=${tr('needsNewer')}></cd-note>` : nothing}
      <div class="pic-grid" role="list" aria-label=${tr('pictures')}>${kept ? [tile(ALBUM_ART, artName(), song ? tr('nowSong', { song }) : tr('ofSong')),
    ...pictures().map((p) => tile(p.id, p.name, pictureText(p), p))] : nothing}</div>
    </cd-stack>`,
    footer: () => html`<span class="left muted dlg-count">${kept ? html`${tr('kept', { n: pictures().length, size: fmtSize(kept.stored) })}
      <cd-help label=${tr('aboutKept')} .text=${limits()}></cd-help>` : nothing}</span>
      <cd-button ?autofocus=${!here} label=${tr('cancel')} @click=${() => dlg.close()}></cd-button>`,
  });
  load();
  return dlg;
}

/** A CSS picture of a colour or gradient background, for the swatch. */
function backgroundCss(b) {
  const stops = (s) => (Array.isArray(s) ? s : []).map((x) => `${x?.color} ${Math.round(num(x?.pos) * 100)}%`).join(', ');
  if (b?.type === 'solid') return String(b.color || '#000');
  if (b?.type === 'linear_gradient') return `linear-gradient(${num(b.angle, 180)}deg, ${stops(b.stops)})`;
  if (b?.type === 'radial_gradient') {
    const c = Array.isArray(b.center) ? b.center : [0.5, 0.5];
    return `radial-gradient(circle at ${num(c[0], 0.5) * 100}% ${num(c[1], 0.5) * 100}%, ${stops(b.stops)})`;
  }
  return '#000';
}

/**
 * The pictures of a dashboard being edited: the one behind it and picture
 * elements. `layout` is the layout being edited (changed in place); `changed()`
 * saves it. `presets` are the built-in layouts, for the background to go back to
 * when the picture is taken away; `song()` names the song playing.
 */
export function lcdPictureSection({ layout, changed, presets = [], song = () => '', name = tr('theScreen') }) {
  const sec = h('section', { class: 'lcd-sec stack' }, h('h3', { class: 'sec-title' }, tr('pictures')));
  const rows = h('div', { class: 'pic-rows' });
  const addBtn = btn(tr('add'), () => choosePicture({
    title: tr('addTo', { name }), song: song(),
    onPick: (id) => { addPicture(layout, id); commit('pic-1'); },
  }), { icon: 'plus', sm: true });
  addBtn.dataset.role = 'pic-add';
  sec.append(rows, h('div', { class: 'inline' }, addBtn),
    h('p', { class: 'help' }, tr('help')));
  // What the background was before a picture, to go back to.
  const original = isPicture(layout.background) || !isObj(layout.background) ? null : clone(layout.background);
  /** Kept pictures by id, for their names. @type {Map<string, any>} */
  let known = new Map();
  /** Puts the names and sizes in the rows again. @type {(() => void)[]} */
  let namers = [];

  function plainBackground() {
    if (original) return clone(original);
    const base = builtInOf(String(layout.name || ''));
    const p = presets.find((x) => x?.name === base && isObj(x.layout) && isObj(x.layout.background) && !isPicture(x.layout.background));
    return p ? clone(p.layout.background) : { type: 'solid', color: '#000000' };
  }
  const titleOf = (id) => (id === ALBUM_ART ? artName() : known.get(id)?.name || (known.size ? tr('gone') : tr('picture')));
  const metaOf = (id) => {
    if (id === ALBUM_ART) { const s = song(); return s ? tr('nowPlaying', { song: s }) : tr('ofSongWhile'); }
    const p = known.get(id);
    return p ? pictureText(p) : known.size ? tr('nothingDrawn') : '';
  };
  /** Saves, draws the rows again and puts the focus back where the user was. */
  function commit(focusRole) {
    changed();
    render();
    const el = focusRole && sec.querySelector(`[data-role="${focusRole}"]`);
    if (el instanceof HTMLElement && (document.activeElement === document.body || !document.activeElement)) el.focus();
    refreshNames();
  }
  /** What a row is, with its picture's name and details kept up to date. */
  function about(what, id) {
    const nameEl = h('span', { class: 'pic-row-name' });
    const metaEl = h('span', { class: 'pic-row-meta' });
    const paint = () => { nameEl.textContent = titleOf(id()); metaEl.textContent = metaOf(id()); };
    namers.push(paint);
    paint();
    return h('div', { class: 'pic-row-main' }, h('span', { class: 'pic-row-what' }, what), nameEl, metaEl);
  }
  const opt = (label, control, grow = false) => h('div', { class: ['pic-opt', grow && 'grow'] }, h('span', { class: 'pic-opt-name' }, label), control);

  function backgroundRow() {
    const b = layout.background;
    if (!isPicture(b)) {
      const swatch = h('span', { class: 'pic-thumb swatch', 'aria-hidden': 'true' });
      swatch.style.background = backgroundCss(b ?? { type: 'solid', color: '#000000' });
      const choose = btn(tr('chooseOne'), () => choosePicture({
        title: tr('behind', { name }), song: song(),
        onPick: (id) => { setBackground(layout, id); commit('pic-bg'); },
      }), { sm: true, icon: 'image' });
      choose.dataset.role = 'pic-bg';
      return h('div', { class: 'pic-row' }, swatch,
        h('div', { class: 'pic-row-main' }, h('span', { class: 'pic-row-what' }, tr('background')),
          h('span', { class: 'pic-row-name' }, b?.type === 'solid' || !b ? tr('aColour') : tr('aGradient')),
          h('span', { class: 'pic-row-meta' }, tr('fromLayout'))),
        h('div', { class: 'pic-row-tools' }, choose));
    }
    const fit = segmented({ label: tr('backgroundFit'), value: b.fit || 'cover', options: FITS, onChange: (v) => { b.fit = v; changed(); } });
    const dim = fader({ value: num(b.dim), min: 0, max: 0.9, percent: true, label: tr('backgroundDim'), onInput: (v) => { b.dim = Math.round(v * 100) / 100; changed(); } });
    const change = btn(tr('change'), () => choosePicture({
      title: tr('behind', { name }), current: b.image, song: song(), onPick: (id) => { b.image = id; commit('pic-bg'); },
    }), { sm: true });
    change.dataset.role = 'pic-bg';
    return h('div', { class: 'pic-row' }, thumb(b.image), about(tr('background'), () => b.image),
      h('div', { class: 'pic-row-tools' }, change,
        iconBtn('x', tr('removeBackground'), () => { layout.background = plainBackground(); commit('pic-bg'); },
          { title: tr('removeBackgroundTitle') })),
      h('div', { class: 'pic-row-opts' }, opt(tr('fit'), fit), opt(tr('darken'), dim.el, true)));
  }

  function elementRow(e, n) {
    const place = placeOf(e.rect);
    const opts = PLACES.map((p) => ({ value: p.id, label: p.label }));
    if (place === 'custom') opts.push({ value: 'custom', label: tr('asLayout') });
    const where = selectInput({
      label: tr('whereLabel', { n }), value: place, options: opts,
      onChange: (v) => { const p = PLACES.find((x) => x.id === v); if (p) { e.rect = [...p.rect]; changed(); } },
    });
    const fit = segmented({ label: tr('fitLabel', { n }), value: e.fit || 'cover', options: FITS, onChange: (v) => { e.fit = v; changed(); } });
    const opacity = fader({ value: num(e.opacity, 1), min: 0.1, max: 1, percent: true, label: tr('opacityLabel', { n }), onInput: (v) => { e.opacity = Math.round(v * 100) / 100; changed(); } });
    const change = btn(tr('change'), () => choosePicture({
      title: tr('pictureOn', { n, name }), current: e.image, song: song(), onPick: (id) => { e.image = id; commit(`pic-${n}`); },
    }), { sm: true });
    change.dataset.role = `pic-${n}`;
    return h('div', { class: 'pic-row' }, thumb(e.image), about(tr('pictureNo', { n }), () => e.image),
      h('div', { class: 'pic-row-tools' }, change,
        iconBtn('trash', tr('remove', { n }), () => {
          const i = layout.elements.indexOf(e);
          if (i >= 0) layout.elements.splice(i, 1);
          commit('pic-add');
        })),
      h('div', { class: 'pic-row-opts' }, opt(tr('place'), where), opt(tr('fit'), fit), opt(tr('opacity'), opacity.el, true)));
  }

  function render() {
    namers = [];
    const els = (Array.isArray(layout.elements) ? layout.elements : []).filter(isPicture);
    fill(rows, backgroundRow(), els.map((e, i) => elementRow(e, i + 1)));
  }
  /** Names come with the kept pictures' list, which an upload loads again. */
  function refreshNames() {
    loadPictures().then((r) => {
      if (!r) { sec.hidden = true; return; }
      known = new Map((Array.isArray(r.pictures) ? r.pictures : []).map((p) => [p.id, p]));
      for (const f of namers) f();
    }).catch(() => {});
  }
  render();
  refreshNames();
  // Drawn again when another editor of the same layout (the designer) changed it.
  sec.refresh = () => { render(); refreshNames(); };
  return sec;
}
