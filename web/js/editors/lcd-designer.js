// The screen designer: a dashboard layout drawn at the screen's own proportions,
// where elements are picked, dragged, resized and added from a palette, with
// their sensor, words, colours and sizes beside it; groups of elements shown
// only in certain games; and themes. It draws the layout as the screen does
// (crates/candela-lcd/src/render): its font, the time, colours by value, the
// screen's zoom and text size; graphs show a made-up past, and "The screen’s
// own picture" shows the screen itself. Every change is
// saved as it is made, as the values above it are (lib/lcd-design.js has the sums).

import { clamp, clone, isObj, num, uid } from '../lib/util.js';
import { humanize } from '../lib/format.js';
import { fieldNames, fillTemplate } from '../lib/lcd.js';
import { editHistory } from '../lib/edit-history.js';
import {
  align, applyTheme, bindTo, BOUND, boundElement, boxOf, colorAt, colorCss, CORNERS, cssOf, distribute, fillTime, FONTS, formatNumber, freeGroupName,
  groupsOf, isTimeName, KINDS, membersOf, moveBy, newElement, parseHex, pasteCopies, removeGroup, renameGroup, reorder, resizeTo, rgbaOf, roleColor,
  roleOf, ROLES, scaledElement, shapedBox, snap, stackAt, suitsOf, TEXT_RANGE, themeOf, thresholdColor, timeFields, timeValues, unionBox, unitSize, withAlpha, within,
  ZOOM_RANGE, gradientEnds, sparkPoints,
} from '../lib/lcd-design.js';
import { getHistory } from '../lib/history.js';
import { availability, bindDefaults, dataItems } from '../lib/lcd-data.js';
import { backdropRects, litLayout } from '../lib/lcd-lighting.js';
import { dataBrowser } from './lcd-data-browser.js';
import { addPack, exportPack, isPack, PACK_FILES } from './pack.js';
import { api, btn, fill, h, icon, iconBtn, on, reportError, storage, toast } from '../core.js';
import { colorField, confirmDialog, fader, formRow, note, numberInput, openMenu, promptDialog, segmented, selectInput, switchInput } from '../ui.js';
import { signalField } from './signal-browser.js';
import { LivePicture } from '../live-picture.js';
import { choosePicture, pictureButton } from './lcd-pictures.js';
import { loadPrograms, pickPrograms, programChips } from './program-picker.js';
import { messages } from '../lib/i18n.js';
import { mergeList, saveMerged } from '../lib/list-change.js';
import { keyed } from '../lib/page-key.js';

const t = messages('screens.designer', {
  title: 'Design',
  help: 'Click an element to change it; drag it to move it and a corner to resize it. Arrow keys nudge it (Shift: by the grid). Every change goes to the screen as you make it.',
  canvas: 'The layout on {name}: elements to pick, drag and resize',
  add: 'Add',
  'kind.ring': 'Gauge',
  'kind.bar': 'Bar',
  'kind.value': 'Number',
  'kind.text': 'Text',
  'kind.sparkline': 'Graph',
  'kind.image': 'Picture',
  'kind.clock': 'Clock',
  'kind.circle': 'Circle',
  'kind.rect': 'Box',
  'kind.particles': 'Particles',
  undo: 'Undo',
  redo: 'Redo',
  duplicate: 'Duplicate',
  remove: 'Delete',
  forward: 'Bring forward',
  backward: 'Send backward',
  snapGrid: 'Snap to the grid',
  gridSize: 'Grid size',
  gridPx: '{n} px',
  livePicture: 'The screen’s own picture',
  livePictureTitle: 'Shows what the screen shows instead of the website’s impression of it',
  'tab.element': 'Element',
  'tab.layers': 'Layers',
  'tab.groups': 'Groups',
  'tab.theme': 'Theme',
  sidePanel: 'What you change',
  nothingSelected: 'Click an element on the screen to change it, or add one with Add.',
  groupSelected: 'The group “{name}”: its elements move together. Click one of them again to change it alone.',
  noElements: 'This layout has no elements yet: add one with Add.',
  sensor: 'Sensor',
  pickSensor: 'Pick a sensor or value',
  label: 'Label',
  unit: 'Unit',
  decimals: 'Decimals',
  min: 'Lowest',
  max: 'Highest',
  text: 'Text',
  textHelp: 'Put a sensor in braces: {cpu.temp:1} shows the CPU temperature with one decimal.',
  fontSize: 'Text size',
  colour: 'Colour',
  labelColour: 'Label colour',
  trackColour: 'Track',
  fill: 'Fill',
  outline: 'Outline',
  outlineWidth: 'Outline width',
  secondHand: 'Second hand',
  marks: 'Marks',
  gradient: 'Colours along it',
  gradientHelp: 'From the accent to the second theme colour, or the colours you choose.',
  firstColour: 'From',
  lastColour: 'To',
  thickness: 'Thickness',
  startAngle: 'Starts at',
  sweep: 'Sweep',
  vertical: 'Fills upwards',
  corner: 'Corner',
  align: 'Aligned',
  'align.left': 'Left',
  'align.center': 'Centre',
  'align.right': 'Right',
  labelPos: 'Label',
  'labelPos.above': 'Above',
  'labelPos.below': 'Below',
  picture: 'Picture',
  choosePicture: 'Choose a picture…',
  noPicture: 'None chosen',
  fit: 'Fit',
  'fit.cover': 'Fill',
  'fit.contain': 'Whole',
  'fit.stretch': 'Stretch',
  opacity: 'Opacity',
  position: 'Position',
  size: 'Size',
  xPercent: 'Left edge, % of the width',
  yPercent: 'Top edge, % of the height',
  wPercent: 'Width, % of the width',
  hPercent: 'Height, % of the height',
  group: 'Group',
  noGroup: 'No group',
  newGroupOption: 'New group…',
  'role.accent': 'Accent',
  'role.secondary': 'Second colour',
  'role.text': 'Text',
  'role.label': 'Labels',
  'role.background': 'Background',
  'role.background_end': 'Gradient end',
  'role.good': 'Good',
  'role.warn': 'Warning',
  'role.critical': 'Critical',
  themeColour: '{name} (theme)',
  ownColour: 'Own colour',
  none: 'None',
  opacityOf: 'Opacity of {what}, in percent',
  layersHelp: 'Later elements are drawn on top of earlier ones.',
  layerUp: 'Bring {what} forward',
  layerDown: 'Send {what} backward',
  groupsHelp: 'Elements in a group move together and can be hidden together, or shown only while certain games or programs run, as the on-screen display’s groups.',
  newGroup: 'New group',
  newGroupFrom: 'New group from the selection',
  groupName: 'Name of the group',
  nameTaken: 'Another group is called that.',
  showGroup: 'Show {name}',
  shows: 'Shows',
  'when.always': 'Always',
  'when.only': 'Only in…',
  'when.except': 'All but…',
  games: 'Games',
  notIn: 'Not in',
  chooseGames: 'Choose games',
  changeGames: 'Change games',
  gamesFor: 'Games for {name}',
  onlyIntro: 'Its elements show only while one of these runs.',
  exceptIntro: 'Its elements show except while one of these runs.',
  noGameYet: 'No game yet: choose some.',
  selectGroup: 'Select',
  deleteGroup: 'Delete group',
  members: { none: 'No elements yet: pick one and choose this group under Element.', one: '1 element', other: '{n} elements' },
  hiddenNow: 'Not on the screen now',
  themes: 'Themes',
  themesHelp: 'A theme colours the whole layout: elements take its colours unless you give them their own. Choosing one changes this layout only.',
  litTheme: 'This screen takes its accent and secondary colour from the lighting (Colours, under Layout), so the drawing shows the lights’ colours in their place. The other colours are the theme’s.',
  useTheme: 'Use the theme {name}',
  yours: 'Yours',
  removeTheme: 'Delete your theme {name}',
  themeRemoved: 'Theme deleted',
  thisTheme: 'This layout’s theme',
  font: 'Font',
  'font.regular': 'Regular',
  'font.bold': 'Bold',
  'font.condensed': 'Narrow',
  'font.italic': 'Slanted',
  corners: 'Corners',
  'corners.round': 'Round',
  'corners.soft': 'Soft',
  'corners.square': 'Square',
  saveTheme: 'Save as my theme…',
  themeName: 'Name of the theme',
  themeSaved: 'Theme “{name}” saved',
  saveThemeFailed: 'Couldn’t save the theme',
  themesFailed: 'Couldn’t load the themes: {why}',
  background: 'Background',
  'bg.solid': 'Colour',
  'bg.gradient': 'Gradient',
  'bg.picture': 'Picture',
  angle: 'Direction',
  dim: 'Darken',
  draftNote: 'The layout as JSON below has changes that are not applied yet. Apply or revert them first.',
  element: '{kind} {n}',
  elementWith: '{kind} “{what}”',
  'tab.data': 'Data',
  'tab.library': 'Layouts',
  help2: 'Shift-click or drag a box around elements to pick several; Alt-click, or click the same spot again, to reach an element under another.',
  copy: 'Copy',
  paste: 'Paste',
  arrange: 'Line up',
  'align.leftEdges': 'Left edges',
  'align.centres': 'Centres across',
  'align.rightEdges': 'Right edges',
  'align.topEdges': 'Top edges',
  'align.middles': 'Middles down',
  'align.bottomEdges': 'Bottom edges',
  distributeAcross: 'Spread out across',
  distributeDown: 'Spread out down',
  manySelected: { one: '1 element picked', other: '{n} elements picked' },
  manyHelp: 'Move them together by dragging one, line them up with Line up, or copy them (also to another screen).',
  pasted: { one: '1 element pasted', other: '{n} elements pasted' },
  notHere: 'Not on this PC',
  missingNote: '{name} isn’t available on this PC: it shows dashes. Pick another value under Data.',
  waitingNote: '{name} has no value now: it shows while its game runs or a song plays.',
  addAs: 'Add as',
  showIn: 'Show in {what}',
  dataTitle: 'Values to show',
  prefix: 'Before',
  suffix: 'After',
  unitGap: 'Unit gap',
  format: 'Number',
  style: 'Style',
  fontOwn: 'Font',
  fontTheme: 'As the theme',
  plate: 'Plate behind',
  plateColour: 'Plate colour',
  padding: 'Padding',
  border: 'Border',
  borderWidth: 'Border width',
  shadow: 'Shadow',
  shadowColour: 'Shadow colour',
  shadowOffset: 'Shadow offset',
  thresholds: 'Colour by value',
  thresholdsHelp: 'Above a value the element takes another colour; the highest one passed wins.',
  above: 'Above',
  aboveValue: 'Above this value',
  addThreshold: 'Add a colour by value',
  removeThreshold: 'Remove this colour by value',
  endAngle: 'Ends at',
  stops: 'Colours along it',
  stopAt: 'At, in percent',
  addStop: 'Add a colour',
  removeStop: 'Remove this colour',
  span: 'Time shown',
  spanSeconds: 'Seconds the graph shows',
  lineWidth: 'Line width',
  libraryHelp: 'Keep layouts to use on any {suits} screen, or pass one on as a file.',
  'suits.round': 'round',
  'suits.square': 'square',
  'suits.tall': 'tall',
  'suits.wide': 'wide',
  myLayouts: 'My layouts',
  noLayouts: 'None kept yet for {suits} screens.',
  saveLayout: 'Keep this layout…',
  layoutName: 'Name of the layout',
  layoutSaved: 'Layout “{name}” kept',
  saveLayoutFailed: 'Couldn’t keep the layout',
  layoutsFailed: 'Couldn’t load your layouts: {why}',
  useLayout: 'Use',
  useLayoutTitle: 'Use {name} on this screen',
  deleteLayout: 'Delete {name}',
  layoutDeleted: 'Layout deleted',
  replaceTitle: 'Replace this screen’s layout?',
  replaceMessage: 'The layout on this screen is replaced by {name}. Undo brings it back.',
  replace: 'Replace',
  exportFile: 'Export…',
  importFile: 'Open a file…',
  importFailed: 'That file holds no screen layout',
  imported: 'Layout “{name}” opened',
});

/** What the designer remembers of each screen while the card is drawn again (after the first change to a preset). */
const kept = new Map();
/** Candela's themes and the user's own (`GET /api/lcd/themes`), loaded once each time a designer opens. */
let themesLoad = null;
const loadThemes = () => {
  if (!themesLoad) themesLoad = api.get('/api/lcd/themes').catch((e) => { themesLoad = null; throw e; });
  return themesLoad;
};
/** The user's own layouts (`GET /api/lcd/layouts`), loaded once each time a designer opens. */
let layoutsLoad = null;
const loadLayouts = () => {
  if (!layoutsLoad) layoutsLoad = api.get('/api/lcd/layouts').catch((e) => { layoutsLoad = null; throw e; });
  return layoutsLoad;
};
/** Both are read again at the next look (an import or another window may have changed them). */
const forgetKept = () => { themesLoad = null; layoutsLoad = null; };
on('reconnected', forgetKept);
/** A kept layout's key: the screens it suits and its name, whatever the case. @param {any} x */
const layoutKey = (x) => `${x?.suits}\u0000${String(x?.name ?? '').toLowerCase()}`;
/** A theme's key: its name, whatever the case. @param {any} x */
const themeKey = (x) => String(x?.name ?? '').toLowerCase();
/**
 * Saves the user's own layouts or themes (`/api/lcd/layouts`, `/api/lcd/themes`)
 * as `yours`, changed from `was`: read again right before, and only that change
 * goes in. Resolves with the service's answer.
 * @param {string} path @param {any[]} was @param {any[]} yours @param {(x: any) => string} key
 */
const saveKept = async (path, was, yours, key) => (await saveMerged({
  read: () => api.get(path),
  merge: (now) => ({ yours: mergeList(was, yours, now?.yours, key) }),
  write: (body) => api.put(path, body),
})).answer;
/** The user's own layouts for screens that `suits` names: `[{ name, suits, layout }]`. @param {string} suits */
export const keptLayouts = async (suits) => ((await loadLayouts()).yours || []).filter((x) => x.suits === suits);
/** Copied elements, for pasting here or on another screen: `{ from, items }`. */
const CLIP = 'screens.designer.clipboard';
const clipboard = () => { const c = storage.get(CLIP, null); return c && Array.isArray(c.items) ? c : null; };

const SVG = 'http://www.w3.org/2000/svg';
const GRIDS = [4, 8, 16, 32];
const CORNERS_AT = ['nw', 'ne', 'sw', 'se'];

/** An SVG element. @param {string} tag @param {Record<string, any>} [attrs] @param {...any} kids */
function s(tag, attrs = {}, ...kids) {
  const el = document.createElementNS(SVG, tag);
  for (const [k, v] of Object.entries(attrs)) if (v !== undefined && v !== null && v !== false) el.setAttribute(k, String(v));
  for (const k of kids.flat()) if (k != null) el.append(k);
  return el;
}

/**
 * Whether `b` has everything `a` has: a layout as the designer sent it, and as
 * it came back with the service's defaults filled in (more fields) and empty ones
 * left out.
 * @param {unknown} a @param {unknown} b @returns {boolean}
 */
function covers(a, b) {
  if (Array.isArray(a)) return Array.isArray(b) && a.length === b.length && a.every((x, i) => covers(x, b[i]));
  if (isObj(a)) return isObj(b) && Object.keys(a).every((k) => (b[k] === undefined && (a[k] == null || (Array.isArray(a[k]) && !a[k].length))) || covers(a[k], b[k]));
  return a === b;
}

/** Where angle `deg` (clockwise from 12 o'clock) of a circle lands. */
const at = (cx, cy, r, deg) => [cx + r * Math.sin((deg * Math.PI) / 180), cy - r * Math.cos((deg * Math.PI) / 180)];

/** An SVG arc path. */
function arc(cx, cy, r, start, sweep) {
  const sw = clamp(sweep, -359.99, 359.99);
  const [x0, y0] = at(cx, cy, r, start);
  const [x1, y1] = at(cx, cy, r, start + sw);
  return `M ${x0} ${y0} A ${r} ${r} 0 ${Math.abs(sw) > 180 ? 1 : 0} ${sw > 0 ? 1 : 0} ${x1} ${y1}`;
}

/* The screens' own font (Barlow SemiBold, which the service draws with), served by
   the service; until it has loaded, or without it, a font like it. Text is laid
   out letter by letter as the service lays it out: no kerning, numbers in the
   font's own equal-width digits, condensed and slanted by a transform, bold with an
   outline of its own colour (crates/candela-lcd/src/render/text.rs). */
const SCREEN_FONT = 'Candela Screen';
const FONT_FAMILY = `"${SCREEN_FONT}", Barlow, "Barlow Semi Condensed", system-ui, sans-serif`;
/** Height of capitals and digits, of the font size (Barlow: 700 of 1000 units). */
const CAP = 0.7;
/** The font's loading, started by the first designer; `then` runs once it is there. @type {Promise<boolean> | null} */
let fontLoad = null;
/** Starts loading the screens' font (once). Resolves to whether it is there. */
function loadScreenFont() {
  if (!fontLoad) {
    fontLoad = (async () => {
      if (typeof FontFace !== 'function' || !document.fonts) return false;
      try {
        // Beside the page: the demo on the website isn't at the address's root.
        const face = new FontFace(SCREEN_FONT, 'url("fonts/barlow-semibold.ttf")', { weight: '600' });
        document.fonts.add(await face.load());
        advances.clear();
        margins.clear();
        return true;
      } catch { return false; }
    })();
  }
  return fontLoad;
}
/** Advances of letters at 1 px (font size 1), measured once each. */
const advances = new Map();
/** @type {CanvasRenderingContext2D | null} */
let measurer = null;
/** The advance of `c` at font size 1. @param {string} c */
function advanceOf(c) {
  let a = advances.get(c);
  if (a === undefined) {
    measurer ??= document.createElement('canvas').getContext('2d');
    if (measurer) { measurer.font = `600 1000px ${FONT_FAMILY}`; a = measurer.measureText(c).width / 1000; } else a = 0.5;
    advances.set(c, a);
  }
  return a;
}
const DIGITS = '0123456789';
/** The font's own equal-width digits (`tnum`) are 538 of its 1000 units wide: every digit of a number gets that cell. */
const digitAdvance = () => 0.538;
/** How far a letter's ink starts inside its cell and ends before it, at font size 1: a number's digits all as its 0. */
const margins = new Map();
const DIGIT_MARGINS = [0.048, 0.048];
/** @param {string} c @param {boolean} tabular @returns {number[]} */
function marginsOf(c, tabular) {
  if (tabular && DIGITS.includes(c)) return DIGIT_MARGINS;
  let m = margins.get(c);
  if (!m) {
    advanceOf(c);
    const box = measurer?.measureText(c);
    m = box ? [-box.actualBoundingBoxLeft / 1000, (box.width - box.actualBoundingBoxRight) / 1000] : [0, 0];
    margins.set(c, m);
  }
  return m;
}
/**
 * How far text moves so that its ink, not its cell, meets the edge it is aligned to, as the screen draws it.
 * @param {string} text @param {number} size @param {string} align @param {boolean} tabular @param {string} style
 */
function inkShift(text, size, align, tabular, style) {
  if (align !== 'left' && align !== 'right') return 0;
  const chars = [...screenText(text)].filter((c) => c.trim());
  if (!chars.length) return 0;
  return (align === 'left' ? -marginsOf(chars[0], tabular)[0] : marginsOf(chars[chars.length - 1], tabular)[1]) * size * widthOf(style);
}
/** How much narrower a style draws (condensed: 86 %). @param {string} style */
const widthOf = (style) => (style === 'condensed' ? 0.86 : 1);
/** The letters as the screen draws them (℃ as °C). @param {string} text */
const screenText = (text) => String(text).replace(/\u2103/g, '°C').replace(/\u2109/g, '°F');
/** Width of `text` at font size `size` in `style`. @param {string} text @param {number} size @param {boolean} tabular @param {string} style */
function measureText(text, size, tabular, style) {
  const d = tabular ? digitAdvance() : 0;
  let w = 0;
  for (const c of screenText(text)) w += tabular && DIGITS.includes(c) ? d : advanceOf(c);
  return w * size * widthOf(style);
}
/** How far apart the two lines of a broken text are, of its size. */
const LINE_PITCH = 1;
/** `text` cut to `max` wide, ending in "…" when cut. @param {string} text @param {number} size @param {boolean} tabular @param {string} style @param {number} max */
function ellipsized(text, size, tabular, style, max) {
  if (measureText(text, size, tabular, style) <= max) return text;
  const chars = [...text];
  while (chars.length) {
    chars.pop();
    while (chars.length && /\s/.test(chars[chars.length - 1])) chars.pop();
    if (measureText(`${chars.join('')}…`, size, tabular, style) <= max) return `${chars.join('')}…`;
  }
  return '…';
}
/** Letters of scripts written without spaces, between which a line may break. @param {string} c */
const wide = (c) => { const n = c.codePointAt(0) ?? 0; return (n >= 0x2e80 && n <= 0x9fff) || (n >= 0xac00 && n <= 0xd7af) || (n >= 0xf900 && n <= 0xfaff) || (n >= 0xff00 && n <= 0xffef) || (n >= 0x20000 && n <= 0x3ffff); };
/**
 * Words from outside (a song's title) too wide for `max` as the screen fits them
 * (render/mod.rs, fit_text): shrunk, but not below half their size; then two
 * lines, at most three quarters of it. What is too long for that fills the first
 * line and ends in "…" on the second.
 * @param {string} text @param {number} size @param {boolean} tabular @param {string} style @param {number} max
 */
function fitText(text, size, tabular, style, max) {
  const fit = (size * max) / measureText(text, size, tabular, style);
  const half = size / 2;
  if (fit >= half) return { size: fit, lines: [text] };
  const chars = [...text];
  /** @type {{ widest: number, a: string, b: string } | null} */
  let even = null, full = null;
  for (let i = 1; i < chars.length; i++) {
    const c = chars[i], p = chars[i - 1];
    let a, b;
    if (/\s/.test(c)) [a, b] = [chars.slice(0, i).join('').trimEnd(), chars.slice(i).join('').trimStart()];
    else if (!/\s/.test(p) && (wide(p) || wide(c))) [a, b] = [chars.slice(0, i).join(''), chars.slice(i).join('')];
    else continue;
    if (!a || !b) continue;
    const first = measureText(a, size, tabular, style);
    const at = { widest: Math.max(first, measureText(b, size, tabular, style)), a, b };
    if (!even || at.widest < even.widest) even = at;
    // (Measured at the full size, so twice the room at half of it.)
    if (first <= max * 2) full = at;
  }
  if (!even) return { size: half, lines: [ellipsized(text, half, tabular, style, max)] };
  const s2 = clamp((size * max) / even.widest, half, size * 0.75);
  const best = even.widest > max * 2 && full ? full : even;
  return { size: s2, lines: [ellipsized(best.a, s2, tabular, style, max), ellipsized(best.b, s2, tabular, style, max)] };
}
/**
 * `text` as an SVG text with its baseline at `y`, anchored at `x` by `align`.
 * @param {string} text @param {{ x: number, y: number, size: number, align?: string, tabular?: boolean, style?: string, fill: string }} o
 */
function glyphs(text, { x, y, size, align = 'center', tabular = false, style = 'regular', fill, ink = inkShift(text, size, align, tabular, style) }) {
  const chars = [...screenText(text)];
  const sx = widthOf(style);
  const d = tabular ? digitAdvance() : 0;
  const xs = [];
  let pen = 0;
  for (const c of chars) {
    xs.push((pen * size).toFixed(2));
    pen += tabular && DIGITS.includes(c) ? d : advanceOf(c);
  }
  const width = pen * size * sx;
  const left = (align === 'left' ? x : align === 'right' ? x - width : x - width / 2) + ink;
  const transform = [`translate(${left} ${y})`, sx !== 1 && `scale(${sx} 1)`, style === 'italic' && 'skewX(-11.31)'].filter(Boolean).join(' ');
  return s('text', {
    x: xs.join(' '), y: 0, transform, 'font-size': size, 'font-family': FONT_FAMILY, 'font-weight': 600, 'font-kerning': 'none', fill,
    ...(tabular ? { class: 'lcd-tnum' } : {}),
    ...(style === 'bold' ? { stroke: fill, 'stroke-width': 0.045 * size, 'stroke-linejoin': 'round' } : {}),
  }, chars.join(''));
}

/**
 * The designer for one screen's layout.
 * @param {{
 *   work: any, screen: { w: number, h: number, round: boolean }, key: string, name: string,
 *   changed: () => void, onStructure?: () => void, signalItems: () => any[], textItems: () => any[],
 *   unitOf: (name: string) => string, values: () => Record<string, any>, picture?: () => LivePicture | null,
 *   blocked?: boolean, signals?: () => any, games?: () => any,
 * }} o
 */
export function lcdDesigner(o) {
  const { work, screen, key } = o;
  const W = Math.max(1, num(screen.w, 480)), H = Math.max(1, num(screen.h, 480));
  const short = Math.min(W, H);
  const scr = { w: W, h: H };
  const st = kept.get(key) || { history: editHistory(), sel: null, tab: 'element', grid: 8, snapOn: true, live: false, data: {} };
  kept.set(key, st);
  const els = () => (Array.isArray(work.elements) ? work.elements : (work.elements = []));
  /** The screen's zoom and text size (1 = as designed), which it draws the layout with. */
  const zoom = () => {
    const k = o.scale?.() || {};
    return { z: clamp(num(k.zoom, 1), ZOOM_RANGE[0], ZOOM_RANGE[1]), t: clamp(num(k.text, 1), TEXT_RANGE[0], TEXT_RANGE[1]) };
  };
  /** The elements as the screen shows them: zoomed, with their text grown. Drawing and boxes use these; changes go to els(). */
  const shown = (list = els()) => { const { z, t: tz } = zoom(); return list.map((e) => scaledElement(e, z, tz)); };
  /** A point of the stage (fractions) in the layout as designed. @param {number} x @param {number} y */
  const designed = (x, y) => { const { z } = zoom(); return [0.5 + (x - 0.5) / z, 0.5 + (y - 0.5) / z]; };
  forgetKept();
  loadScreenFont().then((ok) => { if (ok && stage.isConnected) draw(); });

  const sec = h('section', { class: 'lcd-sec stack lcd-designer', dataset: { role: 'designer' } }, h('h3', { class: 'sec-title' }, t('title')));
  if (o.blocked) {
    sec.append(note(t('draftNote'), 'warn'));
    return { el: sec, refresh() {}, recolour() {}, hold() {} };
  }
  // The history is the screen's for as long as the page is open. A layout changed
  // elsewhere since (another one chosen, the JSON applied) is a step of its own.
  /** The layout as the designer doesn't know it yet: a step of its own (none when it is its own, saved with the service's defaults filled in). */
  const seen = () => st.history.outside(JSON.stringify(work), st.sel, (was, now) => covers(JSON.parse(was), JSON.parse(now)));
  if (!st.started) { st.history.reset(JSON.stringify(work), null); st.started = true; } else seen();

  /* The stage: the drawing, the boxes to pick and the selection */
  const svg = s('svg', { viewBox: `0 0 ${W} ${H}`, class: 'dz-art', 'aria-hidden': 'true', preserveAspectRatio: 'none' });
  const live = new LivePicture({ class: 'dz-live' });
  const boxes = h('div', { class: 'dz-boxes' });
  const stage = h('div', {
    class: ['dz-stage', screen.round && 'round'], tabindex: '0', role: 'group', 'aria-label': t('canvas', { name: o.name }),
    style: { aspectRatio: `${W} / ${H}` }, dataset: { role: 'dz-stage' },
  }, svg, live.el, boxes);
  const stageWrap = h('div', { class: ['dz-stage-wrap', H > W * 1.25 && 'tall'] }, stage);

  /* The toolbar */
  const addBtn = btn(t('add'), () => openMenu(addBtn, KINDS.map((k) => ({ label: t(`kind.${k}`), icon: kindIcon(k), onSelect: () => add(k) }))),
    { sm: true, icon: 'plus', primary: true });
  addBtn.dataset.role = 'dz-add';
  addBtn.setAttribute('aria-haspopup', 'menu');
  const undoBtn = iconBtn('undo', t('undo'), () => undo());
  const redoBtn = iconBtn('redo', t('redo'), () => redo());
  const dupBtn = iconBtn('dup', t('duplicate'), () => duplicate());
  const delBtn = iconBtn('trash', t('remove'), () => removeSel());
  const upBtn = iconBtn('up', t('forward'), () => restack('up'));
  const downBtn = iconBtn('down', t('backward'), () => restack('down'));
  const copyBtn = iconBtn('copy', t('copy'), () => copy());
  const pasteBtn = iconBtn('paste', t('paste'), () => paste());
  const alignBtn = iconBtn('row-h', t('arrange'), () => openMenu(alignBtn, [
    ...[['left', 'leftEdges'], ['center', 'centres'], ['right', 'rightEdges'], ['top', 'topEdges'], ['middle', 'middles'], ['bottom', 'bottomEdges']]
      .map(([how, label]) => ({ label: t(`align.${label}`), onSelect: () => arrange((list, idx) => align(list, idx, /** @type {any} */ (how), scr, measure)) })),
    { label: t('distributeAcross'), disabled: picked().length < 3, onSelect: () => arrange((list, idx) => distribute(list, idx, 'across', scr, measure)) },
    { label: t('distributeDown'), disabled: picked().length < 3, onSelect: () => arrange((list, idx) => distribute(list, idx, 'down', scr, measure)) },
  ]));
  alignBtn.setAttribute('aria-haspopup', 'menu');
  for (const [b, r] of [[undoBtn, 'dz-undo'], [redoBtn, 'dz-redo'], [dupBtn, 'dz-dup'], [delBtn, 'dz-delete'], [upBtn, 'dz-up'], [downBtn, 'dz-down'],
    [copyBtn, 'dz-copy'], [pasteBtn, 'dz-paste'], [alignBtn, 'dz-align']]) b.dataset.role = r;
  const snapBox = h('input', { type: 'checkbox', checked: st.snapOn, dataset: { role: 'dz-snap' }, onchange: (e) => { st.snapOn = e.target.checked; draw(); } });
  const gridSel = selectInput({
    label: t('gridSize'), value: st.grid, options: GRIDS.map((n) => ({ value: n, label: t('gridPx', { n }) })),
    onChange: (v) => { st.grid = Number(v); draw(); }, settle: null,
  });
  const liveBox = h('input', { type: 'checkbox', checked: st.live, dataset: { role: 'dz-live' }, onchange: (e) => { st.live = e.target.checked; draw(); } });
  const tools = h('div', { class: 'dz-tools' },
    addBtn, h('span', { class: 'dz-sep' }), undoBtn, redoBtn, h('span', { class: 'dz-sep' }), copyBtn, pasteBtn, dupBtn, delBtn, upBtn, downBtn, alignBtn,
    h('span', { class: 'dz-sep' }), h('label', { class: 'dz-check' }, snapBox, t('snapGrid')), gridSel,
    o.picture ? h('label', { class: 'dz-check', title: t('livePictureTitle') }, liveBox, t('livePicture')) : null);

  /* The side panel */
  const tabs = segmented({
    label: t('sidePanel'), value: st.tab, cls: 'dz-tabs',
    options: ['element', 'data', 'layers', 'groups', 'theme', 'library'].map((v) => ({ value: v, label: t(`tab.${v}`) })),
    onChange: (v) => { st.tab = v; panel(); },
  });
  const side = h('div', { class: 'dz-panel', dataset: { role: 'dz-panel' } });
  const body = h('div', { class: 'dz-body' }, stageWrap, h('div', { class: 'dz-side' }, tabs, side));
  const helpEl = h('p', { class: 'help' }, t('help'), ' ', t('help2'));
  // Held while the layout as JSON has a draft: Apply would put its own state back over a change made here.
  const heldNote = note(t('draftNote'), 'warn');
  heldNote.hidden = true;
  sec.append(heldNote, tools, body, helpEl);

  /* ─── Saving and history ─── */

  /** After a change: one step of history, saved; `structure` when elements came, went or moved in order. */
  function commit({ structure = false, quiet = false } = {}) {
    st.history.record(JSON.stringify(work), st.sel);
    o.changed();
    if (structure) o.onStructure?.();
    draw();
    if (!quiet) panel();
  }
  function restore(step) {
    if (!step) return;
    const next = JSON.parse(step.state);
    for (const k of Object.keys(work)) if (!(k in next)) delete work[k];
    Object.assign(work, next);
    st.sel = step.extra && validSel(step.extra) ? step.extra : null;
    o.changed();
    o.onStructure?.();
    draw();
    panel();
  }
  const undo = () => restore(st.history.undo());
  const redo = () => restore(st.history.redo());
  const validSel = (sel) => (sel.group != null ? groupsOf(work).some((g) => g.name === sel.group)
    : Array.isArray(sel.list) ? sel.list.some((i) => isObj(els()[i])) : isObj(els()[sel.i]));

  /* ─── Selection ─── */

  /** The indices the selection covers. */
  function picked() {
    if (!st.sel) return [];
    if (st.sel.group != null) return membersOf(work, st.sel.group);
    if (Array.isArray(st.sel.list)) return st.sel.list.filter((i) => isObj(els()[i]));
    return isObj(els()[st.sel.i]) ? [st.sel.i] : [];
  }
  /** Picks `idx`: one element, or several. */
  const pickList = (idx) => (idx.length === 1 ? { i: idx[0] } : idx.length ? { list: [...new Set(idx)].sort((a, b) => a - b) } : null);
  const one = () => (st.sel && st.sel.group == null && !st.sel.list && isObj(els()[st.sel.i]) ? els()[st.sel.i] : null);
  function select(sel) {
    st.sel = sel;
    if (sel && st.tab !== 'element' && st.tab !== 'groups' && st.tab !== 'data') { st.tab = 'element'; tabs.set('element'); }
    draw();
    panel();
  }

  /* ─── Actions ─── */

  function add(kind) {
    const e = newElement(kind);
    const list = els();
    list.push(e);
    st.sel = { i: list.length - 1 };
    st.tab = 'element';
    tabs.set('element');
    st.history.cut();
    commit({ structure: true });
    stage.focus();
  }
  function duplicate() {
    const idx = picked();
    if (!idx.length) return;
    const list = els();
    const copies = idx.map((i) => clone(list[i]));
    for (const c of copies) moveBy(c, 0.03, 0.03);
    list.push(...copies);
    st.sel = st.sel.group != null ? st.sel : pickList(copies.map((_, k) => list.length - copies.length + k));
    st.history.cut();
    commit({ structure: true });
  }
  /** Copies what is picked, for pasting here or on another screen. */
  function copy() {
    const idx = picked();
    if (!idx.length) return;
    storage.set(CLIP, { from: key, items: idx.map((i) => clone(els()[i])) });
    draw();
  }
  function paste() {
    const c = clipboard();
    if (!c || !c.items.length) return;
    const list = els();
    const copies = pasteCopies(c.items, work, c.from === key);
    list.push(...copies);
    // Pasted again, the next copies land a step further.
    if (c.from === key) storage.set(CLIP, { from: key, items: copies.map((x) => clone(x)) });
    st.sel = pickList(copies.map((_, k) => list.length - copies.length + k));
    st.history.cut();
    commit({ structure: true });
    toast(t('pasted', { n: copies.length }), { kind: 'ok' });
    stage.focus();
  }
  /** Lines up or spreads out what is picked. */
  function arrange(fn) {
    const idx = picked();
    if (idx.length < 2) return;
    fn(els(), idx);
    st.history.cut();
    commit();
  }
  /** Binds the picked element to a value from the data browser, or adds one. */
  function useData(it, anchor) {
    const e = one();
    const d = bindDefaults(it, o.values() || {});
    if (e && (BOUND.includes(e.type) || e.type === 'text')) {
      bindTo(e, it.name, d);
      st.history.cut();
      commit();
      return;
    }
    openMenu(anchor, [{ group: t('addAs') }, ...['value', 'ring', 'bar', 'sparkline', 'text'].map((k) => ({
      label: t(`kind.${k}`), icon: kindIcon(k), onSelect: () => addBound(k, it, d, 0.5, 0.5),
    }))]);
  }
  function addBound(kind, it, d, x, y) {
    const list = els();
    list.push(boundElement(kind, it.name, d, x, y, scr, kind === 'value' ? shortTitle(it) : ''));
    st.sel = { i: list.length - 1 };
    st.history.cut();
    commit({ structure: true });
    stage.focus();
  }
  /** Dropped from the data browser at `cx`, `cy` on the page: a menu of what to make there. */
  function dropData(it, cx, cy) {
    const r = stage.getBoundingClientRect();
    if (cx < r.left || cx > r.right || cy < r.top || cy > r.bottom) return false;
    const x = (cx - r.left) / r.width, y = (cy - r.top) / r.height;
    const d = bindDefaults(it, o.values() || {});
    const anchor = h('span', { class: 'dz-drop', style: { left: `${x * 100}%`, top: `${y * 100}%` } });
    boxes.append(anchor);
    const under = stackAt(shown(), x, y, scr, measure).find((i) => BOUND.includes(els()[i].type) || els()[i].type === 'text');
    openMenu(anchor, [
      ...(under != null ? [{ label: t('showIn', { what: name(els()[under], under) }), icon: kindIcon(els()[under].type), onSelect: () => {
        bindTo(els()[under], it.name, d);
        st.sel = { i: under };
        st.history.cut();
        commit();
      } }] : []),
      { group: t('addAs') },
      ...['value', 'ring', 'bar', 'sparkline', 'text'].map((k) => ({ label: t(`kind.${k}`), icon: kindIcon(k), onSelect: () => { const [ax, ay] = designed(snap(x, st.snapOn ? st.grid / W : 0), snap(y, st.snapOn ? st.grid / H : 0)); addBound(k, it, d, ax, ay); } })),
    ]);
    return true;
  }
  /** Replaces the whole layout (a kept one, a file), undoably. */
  function replaceWork(next) {
    for (const k of Object.keys(work)) delete work[k];
    Object.assign(work, clone(next));
    st.sel = null;
    st.history.cut();
    commit({ structure: true });
  }
  function removeSel() {
    const idx = new Set(picked());
    if (!idx.size) return;
    work.elements = els().filter((_, i) => !idx.has(i));
    st.sel = null;
    st.history.cut();
    commit({ structure: true });
  }
  function restack(where) {
    const e = one();
    if (!e) return;
    st.sel = { i: reorder(els(), st.sel.i, where) };
    st.history.cut();
    commit({ structure: true });
  }
  function nudge(dx, dy) {
    const idx = picked();
    if (!idx.length) return;
    for (const i of idx) moveBy(els()[i], dx, dy);
    commit({ quiet: true });
    panel();
  }

  /* ─── Drawing ─── */

  const name = (e, i) => {
    const kind = t(`kind.${e.type}`) === `kind.${e.type}` ? humanize(e.type || '') : t(`kind.${e.type}`);
    const what = e.label || (e.type === 'text' ? e.text : '') || (typeof e.value === 'string' ? e.value : '') || (e.type === 'image' ? e.image : '');
    return what ? t('elementWith', { kind, what: String(what).slice(0, 40) }) : t('element', { kind, n: i + 1 });
  };

  /** The values element `e` shows that this PC lacks (none while the service's signals aren't known). */
  function missingOf(e) {
    const sig = o.signals?.();
    if (!sig) return [];
    const names = e.type === 'text' ? fieldNames(e.text) : typeof e.value === 'string' ? [e.value] : [];
    return names.filter((n) => availability(n, sig, o.games?.()) === 'missing');
  }

  function draw() {
    const theme = themeOf(work);
    drawArt(theme);
    showLive();
    stage.classList.toggle('grid', st.snapOn);
    stage.style.setProperty('--dz-grid-x', `${(st.grid / W) * 100}%`);
    stage.style.setProperty('--dz-grid-y', `${(st.grid / H) * 100}%`);
    const list = shown();
    const sel = new Set(picked());
    fill(boxes);
    list.forEach((e, i) => {
      if (!isObj(e)) return;
      const [x0, y0, x1, y1] = boxOf(e, scr, measure);
      const missing = missingOf(e).length > 0;
      boxes.append(h('div', {
        class: ['dz-box', sel.has(i) && 'on', e.group && 'grouped', missing && 'missing'], role: 'button', 'aria-label': missing ? `${name(e, i)} · ${t('notHere')}` : name(e, i), 'aria-pressed': String(sel.has(i)),
        dataset: { index: String(i), role: `dz-el-${i}` },
        style: { left: `${x0 * 100}%`, top: `${y0 * 100}%`, width: `${Math.max(0.4, (x1 - x0) * 100)}%`, height: `${Math.max(0.4, (y1 - y0) * 100)}%` },
      }, missing ? h('span', { class: 'dz-missing', 'aria-hidden': 'true' }, t('notHere')) : null));
    });
    const b = unionBox([...sel].map((i) => boxOf(list[i], scr, measure)));
    if (b) {
      const frame = h('div', {
        class: ['dz-sel', st.sel?.group != null && 'group'], dataset: { role: 'dz-selection' },
        style: { left: `${b[0] * 100}%`, top: `${b[1] * 100}%`, width: `${(b[2] - b[0]) * 100}%`, height: `${(b[3] - b[1]) * 100}%` },
      });
      if (one()) for (const c of CORNERS_AT) frame.append(h('span', { class: ['dz-handle', c], dataset: { corner: c, role: `dz-handle-${c}` } }));
      if (st.sel?.list) frame.classList.add('many');
      boxes.append(frame);
    }
    const n = picked().length;
    dupBtn.disabled = delBtn.disabled = copyBtn.disabled = !n;
    pasteBtn.disabled = !clipboard();
    alignBtn.disabled = n < 2;
    upBtn.disabled = downBtn.disabled = !one();
    undoBtn.disabled = !st.history.canUndo;
    redoBtn.disabled = !st.history.canRedo;
  }

  /** The card's picture whose changes are followed. @type {LivePicture | null} */
  let followed = null;
  /** The screen's own picture in place of the drawing, when that is chosen: the card's, as the card fetches it. */
  async function showLive() {
    const pic = (st.live && o.picture?.()) || null;
    if (pic && pic !== followed) {
      followed = pic;
      pic.el.addEventListener('picture', showLive);
    }
    if (!pic?.blob) live.clear();
    // One that came while this was being decoded was skipped.
    else if (pic.blob !== live.blob && await live.show(pic.blob)) { showLive(); return; }
    svg.style.visibility = live.el.hidden ? '' : 'hidden';
  }

  /** A value's words as the screen shows them now: the number, unit and label, the size (shrunk to `max_width`) and their widths, in pixels. */
  function valueWords(e, values, style) {
    const v = values[e.value];
    const scaled = typeof v === 'number' && Number.isFinite(v) ? v * num(e.scale, 1) : null;
    const number = `${e.prefix || ''}${formatNumber(scaled, num(e.decimals))}${e.suffix || ''}`;
    const unit = String(e.unit || ''), label = String(e.label || '');
    const us = unitSize(unit, e.unit_gap);
    const widths = (size) => {
      const n = measureText(number, size, true, style);
      const un = unit ? us.gap * size + measureText(unit, size * us.size, false, style) : 0;
      return { n, un, all: Math.max(n + un, measureText(label, size * 0.3, false, style)) };
    };
    let size = num(e.size || 0.1) * short;
    if (typeof e.max_width === 'number') {
      const max = num(e.max_width) * W, w = widths(size).all;
      if (w > max && w > 0) size *= max / w;
    }
    return { scaled, number, unit, label, us, size, widths: widths(size) };
  }

  /** A text's words as the screen shows them now: its lines, their size (fitted to `max_width`) and the widest line, in pixels. */
  function textWords(e, values, times, style) {
    const text = String(e.text ?? '');
    const filled = fillTemplate(fillTime(text, times), values);
    const fields = fieldNames(text).filter((n) => !isTimeName(n));
    const has = !fields.length || fieldNames(text).some((n) => isTimeName(n)) || fields.some((n) => typeof values[n] === 'string' || (typeof values[n] === 'number' && Number.isFinite(values[n])));
    // Even digits for a reading or the time; a date or a song's title keeps the font's own.
    const even = fieldNames(text).some((n) => (isTimeName(n) ? !n.startsWith('date') : typeof values[n] !== 'string'));
    const [str, tabular] = e.fallback != null && !has ? [String(e.fallback), false] : [filled, even];
    let size = num(e.size || 0.06) * short;
    let lines = [str];
    let w = measureText(str, size, tabular, style);
    if (typeof e.max_width === 'number') {
      const max = num(e.max_width) * W;
      if (w > max && w > 0) {
        // A clock, a reading or the user's own words show whole, however small.
        if (fields.some((n) => typeof values[n] === 'string')) ({ size, lines } = fitText(str, size, tabular, style, max));
        else size *= max / w;
        w = Math.max(...lines.map((l) => measureText(l, size, tabular, style)));
      }
    }
    return { tabular, size, lines, w };
  }

  /** How wide a value's or a text's words are as shown now, in short-side units, measured with the screen's font (see boxOf). */
  const measure = (e) => {
    if (!isObj(e) || (e.type !== 'value' && e.type !== 'text')) return undefined;
    const now = new Date();
    const values = { ...timeValues(now), ...(o.values() || {}) };
    const style = e.font || themeOf(work).font || 'regular';
    const w = e.type === 'value' ? valueWords(e, values, style).widths.all : textWords(e, values, timeFields(now), style).w;
    return w / short;
  };

  /** The history of the sparklines' readings, by name and span: asked of the service at most every 30 s. */
  const spark = new Map();
  /** The last samples of sparkline `e`'s reading, oldest first (empty until the service answered). */
  function recent(e) {
    const name = typeof e.value === 'string' ? e.value : '';
    if (!name) return [];
    const samples = Math.max(2, Math.round(num(e.samples, 60)));
    const span = samples * Math.max(50, num(e.interval_ms, 1000));
    const key = `${name}|${samples}|${span}`;
    const got = spark.get(key);
    if (!got || Date.now() - got.at > 30000) {
      spark.set(key, { at: Date.now(), values: got?.values || [] });
      getHistory({ readings: [name], from: Date.now() - span, points: samples }).then((r) => {
        const one = r?.readings?.[0];
        const values = (one?.v || one?.avg || []).filter((x) => typeof x === 'number');
        spark.set(key, { at: Date.now(), values });
        if (values.length && stage.isConnected) draw();
      }).catch(() => {});
    }
    return spark.get(key).values;
  }

  /** The website's impression of the screen, as SVG: in the lighting's colours when the screen takes them. */
  function drawArt(theme) {
    const lit = o.lighting?.()?.now ?? null;
    const look = litLayout(work, lit);
    if (look !== work) theme = themeOf(look);
    const col = (c, fb = 'transparent') => colorCss(c, theme, fb);
    const now = new Date();
    const values = { ...timeValues(now), ...(o.values() || {}) };
    const times = timeFields(now);
    const u = (v) => num(v) * short;
    const px = (v) => num(v) * W, py = (v) => num(v) * H;
    const defs = s('defs');
    const art = [defs];
    let gid = 0;
    const gradient = (stops, x1, y1, x2, y2, user = false) => {
      const id = `dzg${uid('')}${gid++}`;
      defs.append(s('linearGradient', { id, x1, y1, x2, y2, gradientUnits: user ? 'userSpaceOnUse' : null }, stops.map((st2) => s('stop', { offset: clamp(num(st2.pos), 0, 1), 'stop-color': col(st2.color) }))));
      return `url(#${id})`;
    };
    const bg = look.background;
    if (isObj(bg) && bg.type === 'image' && bg.image) {
      art.push(s('rect', { width: W, height: H, fill: '#000' }), s('image', { href: keyed(`/api/lcd/pictures/${encodeURIComponent(bg.image)}`), width: W, height: H, preserveAspectRatio: bg.fit === 'contain' ? 'xMidYMid meet' : bg.fit === 'stretch' ? 'none' : 'xMidYMid slice' }));
      if (num(bg.dim) > 0) art.push(s('rect', { width: W, height: H, fill: `rgba(0,0,0,${num(bg.dim)})` }));
    } else if (isObj(bg) && bg.type === 'linear_gradient' && Array.isArray(bg.stops)) {
      // From corner to corner along the angle, as CSS draws it.
      art.push(s('rect', { width: W, height: H, fill: '#000' }), s('rect', { width: W, height: H, fill: gradient(bg.stops, ...gradientEnds(0, 0, W, H, num(bg.angle, 180)), true) }));
    } else if (isObj(bg) && bg.type === 'radial_gradient' && Array.isArray(bg.stops)) {
      const id = `dzr${uid('')}${gid++}`;
      defs.append(s('radialGradient', { id, gradientUnits: 'userSpaceOnUse', cx: px(num(bg.center?.[0], 0.5)), cy: py(num(bg.center?.[1], 0.5)), r: u(num(bg.radius, 0.5)) },
        bg.stops.filter(isObj).map((st2) => s('stop', { offset: clamp(num(st2.pos), 0, 1), 'stop-color': col(st2.color) }))));
      art.push(s('rect', { width: W, height: H, fill: '#000' }), s('rect', { width: W, height: H, fill: `url(#${id})` }));
    } else {
      art.push(s('rect', { width: W, height: H, fill: col(isObj(bg) ? bg.color : '#000000', '#000') }));
    }
    // The lights behind, blurred, as the screen draws them.
    const behind = backdropRects(look, lit?.backdrop, W, H, num(lit?.amount));
    if (behind) {
      const id = `dzb${uid('')}${gid++}`;
      defs.append(s('filter', { id, x: '-10%', y: '-10%', width: '120%', height: '120%' }, s('feGaussianBlur', { stdDeviation: behind.blur.toFixed(1) })));
      art.push(s('g', { filter: `url(#${id})`, opacity: behind.opacity }, behind.rects.map((r) => s('rect', r))));
    }
    // Where a value stands on its scale; one this PC hasn't yet stands at 62 %, to show the look.
    const frac = (e, v) => {
      const span = num(e.max, 100) - num(e.min);
      return typeof v === 'number' && Number.isFinite(v) ? (span ? clamp((v - num(e.min)) / span, 0, 1) : 0) : 0.62;
    };
    const styleOf = (e) => e.font || theme.font || 'regular';
    // A plate behind words from x0, y0 to x1, y1 (pixels), as the service pads it.
    const plate = (p, x0, y0, x1, y1) => {
      if (!isObj(p)) return;
      const pad = u(Math.max(0, num(p.padding, 0.02)));
      const [x, y, w, hh] = [x0 - pad, y0 - pad, x1 - x0 + 2 * pad, y1 - y0 + 2 * pad];
      art.push(s('rect', { x, y, width: w, height: hh, rx: Math.min(u(Math.max(0, num(p.corner))), w / 2, hh / 2), fill: col(p.color ?? 'text/8'),
        stroke: p.border ? col(p.border) : null, 'stroke-width': p.border ? u(num(p.border_width, 0.008)) : null }));
    };
    // A gauge's colour stops as CSS colours (the theme's when it has none of its own).
    const stopsOf = (e) => (Array.isArray(e.colors) && e.colors.length ? e.colors : e.gradient ? [{ pos: 0, color: 'accent' }, { pos: 1, color: 'secondary' }] : [{ pos: 0, color: 'accent' }])
      .filter(isObj).map((x) => ({ pos: num(x.pos), color: col(x.color, '#2fd1ff') }));
    for (const e of shown(Array.isArray(look.elements) ? look.elements : [])) {
      if (!isObj(e)) continue;
      const v = values[e.value];
      switch (e.type) {
        case 'ring': {
          const [cx, cy, r, w] = [px(e.center?.[0]), py(e.center?.[1]), u(e.radius), u(e.thickness || 0.04)];
          const start = num(e.start_angle, -135), sweep = num(e.sweep, 270);
          const cap = e.round_caps === false || theme.corners !== 'round' ? 'butt' : 'round';
          art.push(s('path', { d: arc(cx, cy, r, start, sweep), fill: 'none', stroke: col(e.track ?? '#ffffff18'), 'stroke-width': w, 'stroke-linecap': cap }));
          const f = frac(e, v), stops = stopsOf(e);
          if (f <= 0.001) break;
          const over = thresholdColor(e.thresholds, v);
          if (!over && e.gradient && stops.length > 1) {
            // The colours spread over the whole scale: each degree of the filled arc in its own colour.
            const n = Math.max(1, Math.ceil(Math.abs(sweep * f)));
            const step = (sweep * f) / n;
            for (let k = 0; k < n; k++) {
              const ends = cap === 'round' && (k === 0 || k === n - 1) ? 'round' : 'butt';
              art.push(s('path', { d: arc(cx, cy, r, start + step * k, step * 1.02 + (k === n - 1 ? 0 : Math.sign(step) * 0.3)), fill: 'none',
                stroke: colorAt(stops, ((k + 0.5) * step) / sweep, stops[0].color), 'stroke-width': w, 'stroke-linecap': ends }));
            }
          } else {
            art.push(s('path', { d: arc(cx, cy, r, start, sweep * f), fill: 'none', stroke: over ? col(over) : colorAt(stops, f, '#2fd1ff'), 'stroke-width': w, 'stroke-linecap': cap }));
          }
          break;
        }
        case 'bar': {
          const [x, y, w, hh] = [px(e.rect?.[0]), py(e.rect?.[1]), px(e.rect?.[2]), py(e.rect?.[3])];
          const rr = theme.corners === 'square' ? 0 : (clamp(Math.min(theme.corners === 'soft' ? 0.35 : 1, num(e.rounding, 1)), 0, 1) * Math.min(w, hh)) / 2;
          art.push(s('rect', { x, y, width: w, height: hh, rx: rr, fill: col(e.track ?? '#ffffff18') }));
          const f = frac(e, v), stops = stopsOf(e);
          if (f <= 0.001) break;
          const over = thresholdColor(e.thresholds, v);
          // A gradient runs over the whole track, so the filled part shows the colours up to where it reaches.
          const paint = over ? col(over) : e.gradient && stops.length > 1
            ? gradient(stops, x, e.vertical ? y + hh : y, e.vertical ? x : x + w, y, true)
            : colorAt(stops, f, '#2fd1ff');
          // At least a full round end long, so a small value stays inside the track's shape.
          if (e.vertical) {
            const fh = Math.min(hh, Math.max(hh * f, 2 * rr));
            art.push(s('rect', { x, y: y + hh - fh, width: w, height: fh, rx: rr, fill: paint }));
          } else art.push(s('rect', { x, y, width: Math.min(w, Math.max(w * f, 2 * rr)), height: hh, rx: rr, fill: paint }));
          break;
        }
        case 'value': {
          const style = styleOf(e);
          const { scaled, number, unit, label, us, size, widths } = valueWords(e, values, style);
          const [x, yc] = [px(e.pos?.[0]), py(e.pos?.[1])];
          const cap = CAP * size, baseline = yc + cap / 2;
          const { n: numW, un: unitW } = widths;
          const total = numW + unitW;
          const align = e.align === 'left' || e.align === 'right' ? e.align : 'center';
          const left = align === 'left' ? x : align === 'right' ? x - total : x - total / 2;
          const unitBase = unit.startsWith('°') ? baseline - cap + CAP * size * us.size : baseline;
          const labelSize = size * 0.3;
          const ly = e.label_pos === 'below' ? yc + cap / 2 + size * 0.16 + CAP * labelSize : yc - cap / 2 - size * 0.16;
          const lx = align === 'left' ? left : align === 'right' ? left + total : left + total / 2;
          if (isObj(e.plate)) {
            const labelW = label ? measureText(label, labelSize, false, style) : 0;
            const wide = Math.max(total, labelW);
            const [x0, x1] = align === 'left' ? [left, left + wide] : align === 'right' ? [lx - wide, lx] : [lx - wide / 2, lx + wide / 2];
            let [y0, y1] = [yc - cap / 2, yc + cap / 2];
            if (label) { if (e.label_pos === 'below') y1 = ly; else y0 = ly - CAP * labelSize; }
            plate(e.plate, x0, y0, x1, y1);
          }
          // Its colour by value: the threshold passed, else its colours over min to max, else its own.
          const own = thresholdColor(e.thresholds, scaled) ?? null;
          const stops = Array.isArray(e.colors) && e.colors.length ? e.colors.filter(isObj).map((c) => ({ pos: num(c.pos), color: col(c.color) })) : [];
          const color = own ? col(own) : stops.length ? colorAt(stops, scaled == null ? 0 : clamp((scaled - num(e.min)) / Math.max(1e-6, num(e.max, 100) - num(e.min)), 0, 1), col(e.color ?? 'text')) : col(e.color ?? 'text');
          const labelColor = col(e.label_color ?? (work.theme ? 'label' : withAlpha(col(e.color ?? 'text').slice(0, 7), 160 / 255)));
          // The number and its unit move as one: the first digit or the last letter meets the edge.
          const ink = unit && align === 'right' ? inkShift(unit, size * us.size, align, false, style) : inkShift(number, size, align, true, style);
          const words = (dx, dy, c, lc) => [
            glyphs(number, { x: left + dx, y: baseline + dy, size, align: 'left', tabular: true, style, fill: c, ink }),
            unit ? glyphs(unit, { x: left + numW + us.gap * size + dx, y: unitBase + dy, size: size * us.size, align: 'left', style, fill: c, ink }) : null,
            label ? glyphs(label, { x: lx + dx, y: ly + dy, size: labelSize, align, style, fill: lc }) : null,
          ].filter(Boolean);
          if (isObj(e.shadow)) {
            const off = Array.isArray(e.shadow.offset) ? e.shadow.offset : [0.006, 0.006];
            const c = col(e.shadow.color ?? '#000000a0');
            art.push(...words(u(num(off[0])), u(num(off[1])), c, c));
          }
          art.push(...words(0, 0, color, labelColor));
          break;
        }
        case 'text': {
          const style = styleOf(e);
          const { tabular, size, lines, w } = textWords(e, values, times, style);
          const cap = CAP * size, yc = py(e.pos?.[1]), x = px(e.pos?.[0]);
          // A second line where the one line was, the first above it.
          const above = (lines.length - 1) * size * LINE_PITCH;
          const align = e.align === 'left' || e.align === 'right' ? e.align : 'center';
          if (isObj(e.plate)) {
            const x0 = align === 'left' ? x : align === 'right' ? x - w : x - w / 2;
            plate(e.plate, x0, yc - above - cap / 2, x0 + w, yc + cap / 2);
          }
          lines.forEach((line, i) => {
            const y = yc + cap / 2 - (lines.length - 1 - i) * size * LINE_PITCH;
            if (isObj(e.shadow)) {
              const off = Array.isArray(e.shadow.offset) ? e.shadow.offset : [0.006, 0.006];
              art.push(glyphs(line, { x: x + u(num(off[0])), y: y + u(num(off[1])), size, align, tabular, style, fill: col(e.shadow.color ?? '#000000a0') }));
            }
            art.push(glyphs(line, { x, y, size, align, tabular, style, fill: col(e.color ?? 'text') }));
          });
          break;
        }
        case 'sparkline': {
          const [x, y, w, hh] = [px(e.rect?.[0]), py(e.rect?.[1]), px(e.rect?.[2]), py(e.rect?.[3])];
          // The reading's last samples, as the screen has them.
          const pts = sparkPoints([...recent(e), ...(typeof v === 'number' ? [v] : [])], { x, y, w, h: hh, line: u(e.line_width || 0.008) }, e);
          if (!pts.length) break;
          const first = pts[0][0], last = pts.at(-1)[0];
          if (e.fill) art.push(s('path', { d: `M ${first} ${y + hh} ${pts.map((p) => `L ${p[0]} ${p[1]}`).join(' ')} L ${last} ${y + hh} Z`, fill: col(e.fill), opacity: 0.6 }));
          art.push(s('polyline', { points: pts.map((p) => p.join(',')).join(' '), fill: 'none', stroke: col(thresholdColor(e.thresholds, v) ?? e.color ?? 'text'), 'stroke-width': u(e.line_width || 0.008), 'stroke-linejoin': 'round', 'stroke-linecap': 'round' }));
          break;
        }
        case 'circle':
          art.push(s('circle', { cx: px(e.center?.[0]), cy: py(e.center?.[1]), r: u(e.radius), fill: col(e.fill, 'none'), stroke: e.stroke ? col(e.stroke) : null, 'stroke-width': u(e.stroke_width || 0.008) }));
          break;
        case 'rect': {
          const [x, y, w, hh] = [px(e.rect?.[0]), py(e.rect?.[1]), px(e.rect?.[2]), py(e.rect?.[3])];
          const rr = theme.corners === 'square' ? 0 : u(theme.corners === 'soft' ? Math.min(0.015, num(e.corner)) : e.corner);
          const paint = Array.isArray(e.stops) && e.stops.length ? gradient(e.stops, ...gradientEnds(x, y, w, hh, num(e.angle, 180)), true) : col(e.fill, 'none');
          art.push(s('rect', { x, y, width: w, height: hh, rx: rr, fill: paint, stroke: e.stroke ? col(e.stroke) : null, 'stroke-width': u(e.stroke_width || 0.008) }));
          break;
        }
        case 'image': {
          const [x, y, w, hh] = shapedBox(e, [px(e.rect?.[0]), py(e.rect?.[1]), px(e.rect?.[2]), py(e.rect?.[3])]);
          const fit = e.fit === 'contain' ? 'xMidYMid meet' : e.fit === 'stretch' ? 'none' : 'xMidYMid slice';
          if (e.image === 'media.art') {
            // The song's cover now, over a neutral stand-in for while nothing plays.
            const m = Math.min(w, hh);
            art.push(s('rect', { x, y, width: w, height: hh, fill: '#3a3d44', opacity: num(e.opacity, 1) }),
              s('circle', { cx: x + w / 2, cy: y + hh / 2, r: m * 0.28, fill: 'none', stroke: '#5c616b', 'stroke-width': Math.max(1, m * 0.03) }),
              s('circle', { cx: x + w / 2, cy: y + hh / 2, r: Math.max(1, m * 0.05), fill: '#5c616b' }));
            const song = String(values['media.title'] ?? '');
            if (song) art.push(s('image', { href: keyed('/api/media/art'), x, y, width: w, height: hh, opacity: num(e.opacity, 1), preserveAspectRatio: fit }));
          } else if (e.image) art.push(s('image', { href: keyed(`/api/lcd/pictures/${encodeURIComponent(e.image)}`), x, y, width: w, height: hh, opacity: num(e.opacity, 1), preserveAspectRatio: fit }));
          else art.push(s('rect', { x, y, width: w, height: hh, fill: '#ffffff10', stroke: '#ffffff40', 'stroke-dasharray': '6 4' }));
          break;
        }
        case 'clock': {
          // Marks for the minutes and hours, and the hands now (crates/candela-lcd/src/render/mod.rs, draw_clock).
          const [cx, cy, r] = [px(e.center?.[0]), py(e.center?.[1]), u(e.radius)];
          const w = u(e.width || 0.02);
          const line = (deg, from, to, width, c) => {
            const [x1, y1] = at(cx, cy, r * from, deg), [x2, y2] = at(cx, cy, r * to, deg);
            art.push(s('line', { x1, y1, x2, y2, stroke: c, 'stroke-width': width, 'stroke-linecap': 'round' }));
          };
          if (e.ticks) {
            const tc = rgbaOf(col(e.ticks));
            for (let k = 0; k < 60; k++) {
              const [from, width] = k % 15 === 0 ? [0.84, w * 0.85] : k % 5 === 0 ? [0.89, w * 0.6] : [0.95, w * 0.28];
              line(k * 6, from, 0.995 - width / Math.max(r, 1e-6) / 2, width, k % 5 === 0 ? cssOf(tc) : cssOf([...tc.slice(0, 3), Math.floor((tc[3] * 3) / 5)]));
            }
          }
          const sec = now.getSeconds(), min = now.getMinutes() + sec / 60, hr = (now.getHours() % 12) + min / 60;
          const c = col(e.color ?? 'text');
          line(hr * 30, 0, 0.52, w * 1.4, c);
          line(min * 6, 0, 0.8, w, c);
          let dot = [w * 1.1, c];
          if (e.second_color) {
            const sc = col(e.second_color);
            line(sec * 6, -0.16, 0.9, Math.max(1, w * 0.36), sc);
            dot = [w * 0.95, sc];
          }
          art.push(s('circle', { cx, cy, r: dot[0], fill: dot[1] }));
          break;
        }
        case 'particles': {
          const [cx, cy, r] = [px(e.center?.[0]), py(e.center?.[1]), u(e.radius)];
          const c = stopsOf({ ...e, gradient: true });
          for (let k = 0; k < Math.min(48, num(e.count, 48)); k++) {
            const [x, y] = at(cx, cy, r + u(num(e.spread, 0.04)) * Math.sin(k * 7.3), (k * 137.5) % 360);
            art.push(s('circle', { cx: x, cy: y, r: u(num(e.size, 0.008)) * (0.4 + 0.6 * ((k * 0.37) % 1)), fill: c[k % c.length].color }));
          }
          break;
        }
        default: break;
      }
    }
    fill(svg, art);
  }

  /* ─── Dragging and resizing ─── */

  /** A copy of the fields that place an element, to move or size it from. */
  const placeOf = (e) => clone({ center: e.center, pos: e.pos, rect: e.rect, radius: e.radius, size: e.size, max_width: e.max_width });
  const putBack = (e, p) => { for (const [k, v] of Object.entries(p)) if (v !== undefined) e[k] = clone(v); };
  let drag = null;
  /** Where the last click (without a drag) was, to click through to what lies beneath. */
  let lastClick = null;
  stage.addEventListener('pointerdown', (ev) => {
    if (ev.button !== 0) return;
    const target = /** @type {HTMLElement} */ (ev.target);
    const rect = stage.getBoundingClientRect();
    const corner = target.dataset?.corner;
    const list = els();
    const fx = (ev.clientX - rect.left) / rect.width, fy = (ev.clientY - rect.top) / rect.height;
    if (corner && one()) {
      const e = one();
      drag = { kind: 'resize', corner, rect, x: ev.clientX, y: ev.clientY, idx: [st.sel.i], from: [placeOf(e)], box: boxOf(shown()[st.sel.i], scr, measure), was: boxOf(e, scr, measure), moved: false };
    } else if (target.dataset?.index) {
      let i = Number(target.dataset.index);
      const g = list[i]?.group;
      const grouped = g && groupsOf(work).some((x) => x.name === g);
      const stack = stackAt(shown(), fx, fy, scr, measure);
      const again = lastClick && Math.hypot(ev.clientX - lastClick.x, ev.clientY - lastClick.y) < 5;
      let alone = null;
      if (ev.shiftKey) {
        // Shift: one more, or one less.
        const now = picked();
        st.sel = pickList(now.includes(i) ? now.filter((k) => k !== i) : [...now, i]);
      } else if (stack.length > 1 && (ev.altKey || (again && st.sel?.i != null && stack.includes(st.sel.i)))) {
        // Alt, or the same spot again: the next element down at this spot, alone.
        const k = stack.indexOf(st.sel?.i ?? -1);
        i = stack[(k + 1) % stack.length];
        st.sel = { i };
      } else if (st.sel?.list?.includes(i)) {
        // Part of what is picked: dragging moves them all.
      } else if (grouped && st.sel?.group === g) alone = i;
      else if (grouped && st.sel?.i !== i) st.sel = { group: g };
      else st.sel = { i };
      // An element in a group picks the whole group first; clicked again (without
      // dragging), itself alone. Dragging moves what is picked.
      const idx = picked();
      const seen = shown();
      drag = { kind: 'move', rect, x: ev.clientX, y: ev.clientY, idx, from: idx.map((k) => placeOf(list[k])), box: unionBox(idx.map((k) => boxOf(seen[k], scr, measure))), moved: false, alone };
      draw();
      if (!idx.length) { drag = null; panel(); return; }
    } else {
      // Empty space: a box drawn by dragging picks what it touches.
      drag = { kind: 'band', rect, x: ev.clientX, y: ev.clientY, fx, fy, moved: false, add: ev.shiftKey ? picked() : [] };
    }
    stage.setPointerCapture(ev.pointerId);
    if (drag.kind !== 'band') st.history.hold(true);
    ev.preventDefault();
    stage.focus({ preventScroll: true });
  });
  stage.addEventListener('pointermove', (ev) => {
    if (!drag) return;
    const dx0 = (ev.clientX - drag.x) / drag.rect.width;
    const dy0 = (ev.clientY - drag.y) / drag.rect.height;
    if (!drag.moved && Math.hypot(ev.clientX - drag.x, ev.clientY - drag.y) < 3) return;
    drag.moved = true;
    const gx = st.snapOn ? st.grid / W : 0, gy = st.snapOn ? st.grid / H : 0;
    const list = els();
    if (drag.kind === 'band') {
      const b = [Math.min(drag.fx, drag.fx + dx0), Math.min(drag.fy, drag.fy + dy0), Math.max(drag.fx, drag.fx + dx0), Math.max(drag.fy, drag.fy + dy0)];
      drag.band = b;
      let el = boxes.querySelector('.dz-band');
      if (!el) { el = h('div', { class: 'dz-band', dataset: { role: 'dz-band' } }); boxes.append(el); }
      Object.assign(/** @type {HTMLElement} */ (el).style, { left: `${b[0] * 100}%`, top: `${b[1] * 100}%`, width: `${(b[2] - b[0]) * 100}%`, height: `${(b[3] - b[1]) * 100}%` });
      return;
    }
    if (drag.kind === 'move') {
      const [x0, y0] = drag.box;
      // Snapped on the screen, moved in the layout as designed.
      const { z } = zoom();
      const dx = (snap(x0 + dx0, gx) - x0) / z, dy = (snap(y0 + dy0, gy) - y0) / z;
      drag.idx.forEach((k, n) => { putBack(list[k], drag.from[n]); moveBy(list[k], dx, dy); });
    } else {
      const b = [...drag.box];
      const c = drag.corner;
      if (c.includes('w')) b[0] = Math.min(snap(b[0] + dx0, gx), b[2] - 0.01);
      if (c.includes('e')) b[2] = Math.max(snap(b[2] + dx0, gx), b[0] + 0.01);
      if (c.includes('n')) b[1] = Math.min(snap(b[1] + dy0, gy), b[3] - 0.01);
      if (c.includes('s')) b[3] = Math.max(snap(b[3] + dy0, gy), b[1] + 0.01);
      const e = list[drag.idx[0]];
      putBack(e, drag.from[0]);
      // The box on the screen, back in the layout as designed: the same edges of the element's own box.
      const [s0, d0] = [drag.box, drag.was];
      const back = (v, k) => d0[k] + ((v - s0[k]) * (d0[k + 2] - d0[k])) / Math.max(1e-9, s0[k + 2] - s0[k]);
      resizeTo(e, /** @type {any} */ ([back(b[0], 0), back(b[1], 1), back(b[2], 0), back(b[3], 1)]), scr, measure);
    }
    draw();
  });
  const endDrag = (ev) => {
    if (!drag) return;
    const d = drag;
    drag = null;
    if (stage.hasPointerCapture?.(ev.pointerId)) stage.releasePointerCapture(ev.pointerId);
    lastClick = d.moved || d.kind === 'band' ? null : { x: d.x, y: d.y };
    if (d.kind === 'band') {
      st.sel = d.moved && d.band ? pickList([...d.add, ...within(shown(), d.band, scr, measure)]) : d.add.length ? st.sel : null;
      draw();
      panel();
      return;
    }
    if (d.alone != null && !d.moved) st.sel = { i: d.alone };
    if (d.moved) commit();
    else { draw(); panel(); }
    st.history.hold(false);
  };
  stage.addEventListener('pointerup', endDrag);
  stage.addEventListener('pointercancel', endDrag);
  stage.addEventListener('keydown', (ev) => {
    const mod = ev.ctrlKey || ev.metaKey;
    const k = ev.key;
    if (mod && k.toLowerCase() === 'z') { ev.preventDefault(); if (ev.shiftKey) redo(); else undo(); return; }
    if (mod && k.toLowerCase() === 'y') { ev.preventDefault(); redo(); return; }
    if (mod && k.toLowerCase() === 'd') { ev.preventDefault(); duplicate(); return; }
    if (mod && k.toLowerCase() === 'c') { ev.preventDefault(); copy(); return; }
    if (mod && k.toLowerCase() === 'x') { ev.preventDefault(); copy(); removeSel(); return; }
    if (mod && k.toLowerCase() === 'v') { ev.preventDefault(); paste(); return; }
    if (mod && k.toLowerCase() === 'a') { ev.preventDefault(); select(pickList(els().map((_, i) => i))); return; }
    if (k === 'Delete' || k === 'Backspace') { if (picked().length) { ev.preventDefault(); removeSel(); } return; }
    if (k === 'Escape') { if (st.sel) { ev.preventDefault(); select(null); } return; }
    const dir = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[k];
    if (dir && picked().length) {
      ev.preventDefault();
      const step = ev.shiftKey ? st.grid : 1;
      nudge((dir[0] * step) / W, (dir[1] * step) / H);
    }
  });

  /* ─── The side panel ─── */

  function panel() {
    const tab = st.tab;
    tabs.set(tab);
    if (tab === 'layers') fill(side, layersPanel());
    else if (tab === 'groups') fill(side, groupsPanel());
    else if (tab === 'theme') fill(side, themePanel());
    else if (tab === 'data') fill(side, dataPanel());
    else if (tab === 'library') fill(side, libraryPanel());
    else fill(side, elementPanel());
  }

  /** A field that changes `e[k]` (a number) and saves. */
  const numField = (e, k, label, { min, max, step = 'any', scale = 1, nullable = false, int = false } = {}) => numberInput({
    value: e[k] == null ? null : Math.round(num(e[k]) * scale * 1000) / 1000, min, max, step, label, nullable, int, width: '84px',
    onChange: (v) => { if (v == null) delete e[k]; else e[k] = v / scale; commit({ quiet: true }); },
  });

  /**
   * A colour that may be the theme's: one of the theme's colours, an own one, or
   * none; with its opacity. `get` and `set` read and write it (`set(null)`: none,
   * or unset); `unset` is how an unset colour draws.
   */
  function colorChoice(get, set, label, { none = false, unset = 'text', role = '' } = {}) {
    const cur = get();
    const shown = cur ?? (none ? null : unset);
    const r = roleOf(shown);
    const hex = parseHex(shown);
    const kind = shown == null ? 'none' : r ? r.role : 'own';
    const alpha = r ? r.alpha : hex ? hex.alpha : 1;
    const theme = themeOf(work);
    const put = (/** @type {string} */ kindNext, a = alpha, own = hex?.hex) => {
      if (kindNext === 'none') set(null);
      else if (kindNext === 'own') set(withAlpha(own || colorCss(shown ?? unset, theme).slice(0, 7), a));
      else set(roleColor(kindNext, a));
      commit();
    };
    const sel = selectInput({
      label, value: kind, settle: null,
      options: [
        ...(none ? [{ value: 'none', label: t('none') }] : []),
        ...ROLES.map((x) => ({ value: x, label: t('themeColour', { name: t(`role.${x}`) }) })),
        { value: 'own', label: t('ownColour') },
      ],
      onChange: (v) => put(v),
    });
    const swatch = kind === 'own' ? colorField(hex?.hex || '#ffffff', (v) => { set(withAlpha(v, alpha)); commit({ quiet: true }); }, { label, compact: true }) : null;
    const op = kind === 'none' ? null : numberInput({
      value: Math.round(alpha * 100), min: 0, max: 100, step: 1, int: true, width: '64px', label: t('opacityOf', { what: label }),
      onChange: (v) => put(kind, v / 100),
    });
    return h('span', { class: 'inline dz-colour', dataset: { role: `dz-colour-${role}` } }, sel, swatch, op, op ? h('span', { class: 'muted' }, '%') : null);
  }

  /** `colorChoice` for field `k` of `e`. */
  const fieldColor = (e, k, label, opts = {}) => colorChoice(() => e[k], (v) => { if (v == null) delete e[k]; else e[k] = v; }, label, { role: k, ...opts });

  /** Colours a gauge or bar may have along it. */
  const MAX_STOPS = 6;

  /** The colours of a gauge or bar: along it from one to the other, or one; the theme's unless set. */
  function colourRange(e) {
    const grad = switchInput({ checked: !!e.gradient, label: t('gradient'), onChange: (v) => { e.gradient = v; commit(); } });
    const own = Array.isArray(e.colors) && e.colors.length ? e.colors : null;
    const ends = () => [own ? own[0].color : 'accent', own ? own.at(-1).color : 'secondary'];
    const end = (which, label) => colorChoice(() => ends()[which], (v) => {
      const [a, b] = ends();
      const next = which === 0 ? [v ?? a, b] : [a, v ?? b];
      e.colors = e.gradient ? [{ pos: 0, color: next[0] }, { pos: 1, color: next[1] }] : [{ pos: 0, color: next[0] }];
    }, label, { role: which === 0 ? 'from' : 'to' });
    if (!e.gradient) return [formRow(t('gradient'), grad, t('gradientHelp')), formRow(t('colour'), end(0, t('colour')))];
    // Along it: each colour at its place, in percent of the way.
    const stops = () => {
      if (!Array.isArray(e.colors) || e.colors.length < 2) e.colors = [{ pos: 0, color: ends()[0] }, { pos: 1, color: ends()[1] }];
      return e.colors;
    };
    const list = own && own.length > 1 ? own : [{ pos: 0, color: ends()[0] }, { pos: 1, color: ends()[1] }];
    const sorted = () => { stops().sort((x, y) => num(x.pos) - num(y.pos)); };
    const rowsS = list.map((c, k) => h('span', { class: 'inline dz-stop', dataset: { role: `dz-stop-${k}` } },
      numberInput({
        value: Math.round(num(c.pos) * 100), min: 0, max: 100, step: 1, int: true, width: '64px', label: t('stopAt'),
        onChange: (v) => { stops()[k].pos = clamp(num(v) / 100, 0, 1); sorted(); commit(); },
      }),
      h('span', { class: 'muted' }, '%'),
      colorChoice(() => list[k].color, (v) => { stops()[k].color = v ?? 'accent'; }, t('stops'), { role: `stop-${k}` }),
      list.length > 2 ? iconBtn('x', t('removeStop'), () => { stops().splice(k, 1); commit(); }) : null));
    const add = list.length < MAX_STOPS ? btn(t('addStop'), () => {
      const s2 = stops();
      // Halfway along the widest gap between two colours.
      let at = 0, gap = -1;
      for (let k = 1; k < s2.length; k++) {
        const g = num(s2[k].pos) - num(s2[k - 1].pos);
        if (g > gap) { gap = g; at = k - 1; }
      }
      s2.splice(at + 1, 0, { pos: Math.round(((num(s2[at].pos) + num(s2[at + 1].pos)) / 2) * 100) / 100, color: 'warn' });
      commit();
    }, { sm: true, icon: 'plus' }) : null;
    if (add) add.dataset.role = 'dz-add-stop';
    return [formRow(t('gradient'), h('div', { class: 'stack' }, grad, ...rowsS, add ? h('div', {}, add) : null), t('gradientHelp'))];
  }

  function elementPanel() {
    const list = els();
    if (!list.length) return h('p', { class: 'help' }, t('noElements'));
    if (st.sel?.group != null) {
      return h('div', { class: 'stack' }, h('p', { class: 'help' }, t('groupSelected', { name: st.sel.group })),
        h('div', { class: 'inline' }, btn(t('tab.groups'), () => { st.tab = 'groups'; panel(); }, { sm: true, icon: 'layers' })));
    }
    if (st.sel?.list) {
      const n = picked().length;
      return h('div', { class: 'stack', dataset: { role: 'dz-many' } }, h('h4', { class: 'dz-what' }, t('manySelected', { n })), h('p', { class: 'help' }, t('manyHelp')),
        h('div', { class: 'inline' }, btn(t('arrange'), () => alignBtn.click(), { sm: true, icon: 'row-h' }), btn(t('copy'), () => copy(), { sm: true, icon: 'copy' }),
          btn(t('newGroupFrom'), () => newGroup(picked()), { sm: true, icon: 'layers' })));
    }
    const e = one();
    if (!e) return h('p', { class: 'help' }, t('nothingSelected'));
    const i = st.sel.i;
    const rows = [];
    const form = h('div', { class: 'form dz-form' });
    const lacking = missingOf(e);
    const missNote = lacking.length ? note(t('missingNote', { name: lacking.join(', ') }), 'warn') : null;
    missNote?.setAttribute('data-role', 'dz-missing-note');
    if (!lacking.length && typeof e.value === 'string' && o.signals?.() && availability(e.value, o.signals(), o.games?.()) === 'waiting') rows.push([h('div', { class: 'span-all' }, note(t('waitingNote', { name: e.value })))]);
    if (BOUND.includes(e.type) && (typeof e.value === 'string' || e.type !== 'particles')) {
      const input = h('input', { type: 'text', value: e.value || '', placeholder: t('pickSensor'), 'aria-label': t('sensor'), dataset: { role: 'dz-sensor' } });
      const use = (it) => {
        e.value = it.value;
        const unit = it.unit ?? o.unitOf(it.value);
        const range = Array.isArray(it.range) ? it.range : unit === '°C' ? [25, 95] : unit === '%' ? [0, 100] : unit === 'RPM' ? [0, 3000] : null;
        if (range && e.type !== 'sparkline') { e.min = range[0]; e.max = range[1]; }
        if (e.type === 'value' && unit) e.unit = unit === '°C' && String(e.unit || '').startsWith('°') ? e.unit : unit;
        commit();
      };
      const field = signalField(input, o.signalItems, { onPick: use });
      input.addEventListener('change', () => { const v = input.value.trim(); if (v && v !== e.value) use({ value: v }); });
      rows.push(formRow(t('sensor'), field.el));
    }
    const text = (k, label, role) => h('input', {
      type: 'text', value: e[k] ?? '', spellcheck: 'false', 'aria-label': label, dataset: { role },
      onchange: (ev) => { const v = ev.target.value; if (v) e[k] = v; else delete e[k]; commit({ quiet: true }); },
    });
    const px = (k) => numberInput({
      value: Math.round(num(e[k]) * short), min: 1, max: short * 2, step: 1, int: true, width: '84px', label: t('fontSize'),
      onChange: (v) => { e[k] = Math.round((v / short) * 10000) / 10000; commit({ quiet: true }); },
    });
    const choice = (k, opts, label, def) => segmented({ label, value: e[k] ?? def, options: opts.map((v) => ({ value: v, label: t(`${k === 'label_pos' ? 'labelPos' : k}.${v}`) })), onChange: (v) => { e[k] = v; commit({ quiet: true }); } });
    switch (e.type) {
      case 'value':
        rows.push(formRow(t('label'), text('label', t('label'), 'dz-label')), formRow(t('unit'), text('unit', t('unit'), 'dz-unit')),
          formRow(t('decimals'), numField(e, 'decimals', t('decimals'), { min: 0, max: 6, step: 1, int: true })),
          formRow(t('format'), h('span', { class: 'inline' }, small(text('prefix', t('prefix'), 'dz-prefix'), t('prefix')), small(text('suffix', t('suffix'), 'dz-suffix'), t('suffix')))),
          formRow(t('unitGap'), numField(e, 'unit_gap', t('unitGap'), { min: 0, max: 100, scale: 100, step: 1, nullable: true })),
          formRow(t('fontSize'), px('size')), formRow(t('colour'), fieldColor(e, 'color', t('colour'))),
          formRow(t('labelColour'), fieldColor(e, 'label_color', t('labelColour'), { unset: 'label' })),
          formRow(t('align'), choice('align', ['left', 'center', 'right'], t('align'), 'center')),
          formRow(t('labelPos'), choice('label_pos', ['above', 'below'], t('labelPos'), 'above')),
          ...thresholdRows(e), ...styleRows(e));
        break;
      case 'text': {
        const input = h('input', { type: 'text', value: e.text ?? '', spellcheck: 'false', 'aria-label': t('text'), dataset: { role: 'dz-text' } });
        input.addEventListener('input', () => { e.text = input.value; draw(); });
        input.addEventListener('change', () => { e.text = input.value; commit({ quiet: true }); });
        rows.push(formRow(t('text'), input, t('textHelp')), formRow(t('fontSize'), px('size')), formRow(t('colour'), fieldColor(e, 'color', t('colour'))),
          formRow(t('align'), choice('align', ['left', 'center', 'right'], t('align'), 'center')), ...styleRows(e));
        break;
      }
      case 'ring':
        rows.push(formRow(t('min'), numField(e, 'min', t('min'))), formRow(t('max'), numField(e, 'max', t('max'))),
          formRow(t('thickness'), numField(e, 'thickness', t('thickness'), { min: 0.1, max: 200, scale: short, step: 1 })),
          formRow(t('startAngle'), numField(e, 'start_angle', t('startAngle'), { min: -360, max: 360, step: 5 })),
          formRow(t('endAngle'), numberInput({
            value: num(e.start_angle, -135) + num(e.sweep, 270), min: -360, max: 720, step: 5, label: t('endAngle'), width: '84px',
            onChange: (v) => { e.sweep = clamp(v - num(e.start_angle, -135), 1, 360); commit({ quiet: true }); panel(); },
          })),
          formRow(t('sweep'), numField(e, 'sweep', t('sweep'), { min: 1, max: 360, step: 5 })),
          ...colourRange(e), formRow(t('trackColour'), fieldColor(e, 'track', t('trackColour'), { unset: '#ffffff18' })), ...thresholdRows(e));
        break;
      case 'bar':
        rows.push(formRow(t('min'), numField(e, 'min', t('min'))), formRow(t('max'), numField(e, 'max', t('max'))),
          formRow(t('vertical'), switchInput({ checked: !!e.vertical, label: t('vertical'), onChange: (v) => { e.vertical = v; commit({ quiet: true }); } })),
          ...colourRange(e), formRow(t('trackColour'), fieldColor(e, 'track', t('trackColour'), { unset: '#ffffff18' })), ...thresholdRows(e));
        break;
      case 'sparkline':
        rows.push(formRow(t('min'), numField(e, 'min', t('min'), { nullable: true })), formRow(t('max'), numField(e, 'max', t('max'), { nullable: true })),
          formRow(t('span'), numberInput({
            value: Math.round((num(e.samples, 60) * num(e.interval_ms, 1000)) / 1000), min: 10, max: 3600, step: 10, int: true, label: t('spanSeconds'), width: '84px',
            onChange: (v) => { e.interval_ms = clamp(Math.round((v * 1000) / num(e.samples, 60)), 50, 600000); commit({ quiet: true }); },
          }), t('spanSeconds')),
          formRow(t('lineWidth'), numField(e, 'line_width', t('lineWidth'), { min: 0.5, max: 40, scale: short, step: 0.5 })),
          formRow(t('colour'), fieldColor(e, 'color', t('colour'))), formRow(t('fill'), fieldColor(e, 'fill', t('fill'), { none: true })), ...thresholdRows(e));
        break;
      case 'circle': case 'rect':
        rows.push(formRow(t('fill'), fieldColor(e, 'fill', t('fill'), { none: true })), formRow(t('outline'), fieldColor(e, 'stroke', t('outline'), { none: true })),
          formRow(t('outlineWidth'), numField(e, 'stroke_width', t('outlineWidth'), { min: 0.5, max: 100, scale: short, step: 1 })));
        if (e.type === 'rect') rows.push(formRow(t('corner'), numField(e, 'corner', t('corner'), { min: 0, max: 500, scale: short, step: 1 })));
        break;
      case 'clock':
        rows.push(formRow(t('colour'), fieldColor(e, 'color', t('colour'))), formRow(t('secondHand'), fieldColor(e, 'second_color', t('secondHand'), { none: true })),
          formRow(t('marks'), fieldColor(e, 'ticks', t('marks'), { none: true })));
        break;
      case 'image': {
        const pick = pictureButton({ id: e.image, empty: t('choosePicture'), onClick: () => choosePicture({ current: e.image || null, onPick: (id) => { e.image = id; commit({ structure: true }); } }) });
        pick.dataset.role = 'dz-picture';
        rows.push(formRow(t('picture'), pick),
          formRow(t('fit'), choice('fit', ['cover', 'contain', 'stretch'], t('fit'), 'cover')),
          formRow(t('opacity'), numField(e, 'opacity', t('opacity'), { min: 0, max: 100, scale: 100, step: 5 })));
        break;
      }
      case 'particles':
        rows.push(...colourRange(e));
        break;
      default: break;
    }
    // Where it is, in percent: for exact placing.
    const [x0, y0, x1, y1] = boxOf(e, scr, measure);
    const pct = (v, label, fn) => numberInput({ value: Math.round(v * 1000) / 10, step: 0.5, label, width: '72px', onChange: (n) => { fn(n / 100); commit({ quiet: true }); } });
    rows.push(formRow(t('position'), h('span', { class: 'inline' },
      pct(x0, t('xPercent'), (v) => moveBy(e, v - x0, 0)), pct(y0, t('yPercent'), (v) => moveBy(e, 0, v - y0)))));
    rows.push(formRow(t('size'), h('span', { class: 'inline' },
      pct(x1 - x0, t('wPercent'), (v) => resizeTo(e, [x0, y0, x0 + v, y1], scr, measure)), pct(y1 - y0, t('hPercent'), (v) => resizeTo(e, [x0, y0, x1, y0 + v], scr, measure)))));
    const groups = groupsOf(work);
    const gsel = selectInput({
      label: t('group'), value: e.group ?? '', settle: null,
      options: [{ value: '', label: t('noGroup') }, ...groups.map((g) => ({ value: g.name, label: g.name })), { value: '\u0000new', label: t('newGroupOption') }],
      onChange: (v) => {
        if (v === '\u0000new') { newGroup([i]); return; }
        if (v) e.group = v; else delete e.group;
        if (!groups.length) delete work.groups;
        commit();
      },
    });
    gsel.dataset.role = 'dz-group';
    rows.push(formRow(t('group'), gsel));
    form.append(...rows.flat());
    return h('div', { class: 'stack' }, h('h4', { class: 'dz-what' }, name(e, i)), missNote, form);
  }

  /** A short field with its own label. */
  function small(input, label) {
    input.setAttribute('aria-label', label);
    input.setAttribute('placeholder', label);
    input.style.width = '84px';
    return input;
  }

  /** Colours by value: "above 80 → critical", the highest passed wins. */
  function thresholdRows(e) {
    const list = Array.isArray(e.thresholds) ? e.thresholds : [];
    const put = () => { if (!list.length) delete e.thresholds; else e.thresholds = list; };
    const rowsT = list.map((r, k) => h('span', { class: 'inline dz-threshold', dataset: { role: `dz-threshold-${k}` } },
      h('span', { class: 'muted' }, t('above')),
      numberInput({ value: num(r.above), step: 'any', label: t('aboveValue'), width: '72px', onChange: (v) => { r.above = num(v); put(); commit({ quiet: true }); } }),
      colorChoice(() => r.color, (v) => { r.color = v ?? 'critical'; put(); }, t('thresholds'), { role: `threshold-${k}` }),
      iconBtn('x', t('removeThreshold'), () => { list.splice(k, 1); put(); commit(); })));
    const addT = btn(t('addThreshold'), () => {
      const top = list.reduce((m, r) => Math.max(m, num(r.above)), -Infinity);
      const max = num(e.max, 100), min = num(e.min, 0);
      list.push(list.length ? { above: Math.min(max, top + (max - min) * 0.1), color: 'critical' } : { above: min + (max - min) * 0.8, color: 'warn' });
      put();
      commit();
    }, { sm: true, icon: 'plus' });
    addT.dataset.role = 'dz-add-threshold';
    return [formRow(t('thresholds'), h('div', { class: 'stack' }, ...rowsT, h('div', {}, addT)), t('thresholdsHelp'))];
  }

  /** A number's or text's own font, plate and shadow. */
  function styleRows(e) {
    const out = [];
    const fontSel = selectInput({
      label: t('fontOwn'), value: e.font ?? '', settle: null,
      options: [{ value: '', label: t('fontTheme') }, ...FONTS.map((f) => ({ value: f, label: t(`font.${f}`) }))],
      onChange: (v) => { if (v) e.font = v; else delete e.font; commit({ quiet: true }); },
    });
    fontSel.dataset.role = 'dz-font';
    out.push(formRow(t('fontOwn'), fontSel));
    const plateSw = switchInput({ checked: isObj(e.plate), label: t('plate'), onChange: (v) => { if (v) e.plate = { color: 'text/8', corner: 0.015, padding: 0.015 }; else delete e.plate; commit(); } });
    plateSw.dataset.role = 'dz-plate';
    out.push(formRow(t('plate'), plateSw));
    if (isObj(e.plate)) {
      const p = e.plate;
      out.push(formRow(t('plateColour'), fieldColor(p, 'color', t('plateColour'), { unset: 'text/8' })),
        formRow(t('corner'), numField(p, 'corner', t('corner'), { min: 0, max: 200, scale: short, step: 1 })),
        formRow(t('padding'), numField(p, 'padding', t('padding'), { min: 0, max: 200, scale: short, step: 1 })),
        formRow(t('border'), fieldColor(p, 'border', t('border'), { none: true })));
      if (p.border) out.push(formRow(t('borderWidth'), numField(p, 'border_width', t('borderWidth'), { min: 0.5, max: 40, scale: short, step: 0.5 })));
    }
    const shadowSw = switchInput({ checked: isObj(e.shadow), label: t('shadow'), onChange: (v) => { if (v) e.shadow = { color: '#000000a0', offset: [0.006, 0.006] }; else delete e.shadow; commit(); } });
    shadowSw.dataset.role = 'dz-shadow';
    out.push(formRow(t('shadow'), shadowSw));
    if (isObj(e.shadow)) {
      const sh = e.shadow;
      const off = Array.isArray(sh.offset) ? sh.offset : [0.006, 0.006];
      const offIn = numberInput({ value: Math.round(num(off[0]) * short * 10) / 10, min: 0, max: 40, step: 0.5, label: t('shadowOffset'), width: '72px',
        onChange: (v) => { const d = Math.round((num(v) / short) * 10000) / 10000; sh.offset = [d, d]; commit({ quiet: true }); } });
      out.push(formRow(t('shadowColour'), fieldColor(sh, 'color', t('shadowColour'), { unset: '#000000a0' })), formRow(t('shadowOffset'), offIn));
    }
    return [[h('h5', { class: 'dz-sub span-all' }, t('style'))], ...out];
  }

  function dataPanel() {
    return h('div', { class: 'stack' }, h('h4', { class: 'dz-what' }, t('dataTitle')), dataBrowser({
      items: () => dataItems(o.signals?.() || {}, o.games?.()),
      signals: () => o.signals?.() || {},
      games: () => o.games?.(),
      onPick: (it, row) => useData(it, row),
      onDrop: (it, x, y) => dropData(it, x, y),
      current: () => (typeof one()?.value === 'string' ? one().value : null),
      state: st.data,
    }));
  }

  /** My layouts for this kind of screen, and layouts as files. */
  function libraryPanel() {
    const suits = suitsOf(screen);
    const listEl = h('div', { class: 'stack dz-library', dataset: { role: 'dz-library' } });
    const save = btn(t('saveLayout'), async () => {
      const nm = await promptDialog({ title: t('saveLayout'), label: t('layoutName'), value: String(work.name || '') });
      if (!nm || !String(nm).trim()) return;
      try {
        const data = await loadLayouts();
        const mine = { name: String(nm).trim(), suits, layout: clone(work) };
        const was = data.yours || [];
        const yours = [...was.filter((x) => !(x.suits === suits && x.name.toLowerCase() === mine.name.toLowerCase())), mine];
        layoutsLoad = Promise.resolve(await saveKept('/api/lcd/layouts', was, yours, layoutKey));
        toast(t('layoutSaved', { name: mine.name }), { kind: 'ok' });
        panel();
      } catch (err) { reportError(err, t('saveLayoutFailed')); }
    }, { sm: true, icon: 'download', primary: true });
    save.dataset.role = 'dz-save-layout';
    const exp = btn(t('exportFile'), () => exportPack({ screen: { name: String(work.name || ''), suits, size: [screen.w, screen.h], layout: clone(work) } }), { sm: true, icon: 'upload' });
    exp.dataset.role = 'dz-export';
    const picker = h('input', { type: 'file', accept: `${PACK_FILES},.json,application/json`, hidden: true, dataset: { role: 'dz-import-file' } });
    picker.addEventListener('change', async () => {
      const f = picker.files?.[0];
      picker.value = '';
      if (!f) return;
      if (isPack(f)) {
        await addPack({ file: f, onAdded: () => { layoutsLoad = null; panel(); } });
        return;
      }
      try {
        const data = JSON.parse(await f.text());
        const lay = isObj(data?.layout) ? data.layout : data;
        if (!isObj(lay) || !Array.isArray(lay.elements)) throw new Error('no layout');
        replaceWork(lay);
        toast(t('imported', { name: lay.name || f.name }), { kind: 'ok' });
      } catch { toast(t('importFailed'), { kind: 'warn' }); }
    });
    const imp = btn(t('importFile'), () => picker.click(), { sm: true, icon: 'folder' });
    imp.dataset.role = 'dz-import';
    loadLayouts().then((data) => {
      const mine = (data.yours || []).filter((x) => x.suits === suits);
      if (!mine.length) { fill(listEl, h('p', { class: 'help' }, t('noLayouts', { suits: t(`suits.${suits}`) }))); return; }
      fill(listEl, ...mine.map((x) => h('div', { class: 'inline dz-kept', dataset: { role: 'dz-kept', name: x.name } },
        h('span', { class: 'grow' }, x.name),
        btn(t('useLayout'), async () => {
          if (els().length && !(await confirmDialog({ title: t('replaceTitle'), message: t('replaceMessage', { name: x.name }), confirm: t('replace'), danger: false }))) return;
          replaceWork(x.layout);
        }, { sm: true, title: t('useLayoutTitle', { name: x.name }) }),
        iconBtn('trash', t('deleteLayout', { name: x.name }), async () => {
          try {
            const was = (await loadLayouts()).yours || [];
            const yours = was.filter((y) => !(y.suits === x.suits && y.name === x.name));
            layoutsLoad = Promise.resolve(await saveKept('/api/lcd/layouts', was, yours, layoutKey));
            toast(t('layoutDeleted'), { kind: 'ok' });
            panel();
          } catch (err) { reportError(err, t('saveLayoutFailed')); }
        }))));
    }).catch((err) => fill(listEl, note(t('layoutsFailed', { why: err.message }), 'warn')));
    return h('div', { class: 'stack' }, h('p', { class: 'help' }, t('libraryHelp', { suits: t(`suits.${suits}`) })),
      h('h4', { class: 'dz-what' }, t('myLayouts')), listEl, h('div', { class: 'inline' }, save), h('div', { class: 'inline' }, exp, imp, picker));
  }

  function layersPanel() {
    const list = els();
    if (!list.length) return h('p', { class: 'help' }, t('noElements'));
    const rows = h('ol', { class: 'dz-layers', reversed: true });
    for (let i = list.length - 1; i >= 0; i--) {
      const e = list[i];
      if (!isObj(e)) continue;
      const what = name(e, i);
      const on = picked().includes(i);
      rows.append(h('li', { class: ['dz-layer', on && 'on'] },
        h('button', { type: 'button', class: 'dz-layer-pick', 'aria-pressed': String(on), dataset: { role: `dz-layer-${i}` }, onclick: (/** @type {MouseEvent} */ ev) => {
          // Shift: one more, or one less, staying in the list.
          if (!ev.shiftKey) { select({ i }); return; }
          const now = picked();
          st.sel = pickList(now.includes(i) ? now.filter((k) => k !== i) : [...now, i]);
          draw();
          panel();
        } },
          icon(kindIcon(e.type)), h('span', {}, what), e.group ? h('span', { class: 'chip-sm' }, e.group) : null),
        iconBtn('up', t('layerUp', { what }), () => { st.sel = { i: reorder(list, i, 'up') }; st.history.cut(); commit({ structure: true }); }, { disabled: i === list.length - 1 }),
        iconBtn('down', t('layerDown', { what }), () => { st.sel = { i: reorder(list, i, 'down') }; st.history.cut(); commit({ structure: true }); }, { disabled: i === 0 })));
    }
    return h('div', { class: 'stack' }, rows, h('p', { class: 'help' }, t('layersHelp')));
  }

  /** A new group, with the elements `members` in it. */
  function newGroup(members) {
    const g = { name: freeGroupName(work), when: 'always' };
    groupsOf(work).push(g);
    for (const i of members) if (isObj(els()[i])) els()[i].group = g.name;
    st.sel = members.length ? { group: g.name } : st.sel;
    st.tab = 'groups';
    tabs.set('groups');
    st.history.cut();
    commit();
  }

  function groupsPanel() {
    const groups = groupsOf(work);
    if (!groups.length) delete work.groups;
    const sel = picked();
    const addG = btn(sel.length && st.sel?.group == null ? t('newGroupFrom') : t('newGroup'), () => newGroup(st.sel?.group == null ? sel : []), { sm: true, icon: 'plus' });
    addG.dataset.role = 'dz-new-group';
    const cards = (work.groups || []).map((g) => groupCard(g));
    return h('div', { class: 'stack' }, h('p', { class: 'help' }, t('groupsHelp')), ...cards, h('div', { class: 'inline' }, addG));
  }

  function groupCard(g) {
    const n = membersOf(work, g.name).length;
    const nameIn = h('input', { type: 'text', value: g.name, maxlength: 64, spellcheck: 'false', 'aria-label': t('groupName'), dataset: { role: 'dz-group-name' } });
    nameIn.addEventListener('change', () => {
      const was = g.name;
      if (renameGroup(work, was, nameIn.value)) { if (st.sel?.group === was) st.sel = { group: g.name }; commit(); } else { nameIn.value = g.name; toast(t('nameTaken'), { kind: 'warn' }); }
    });
    const shown = switchInput({ checked: !g.hidden, label: t('showGroup', { name: g.name }), onChange: (v) => { if (v) delete g.hidden; else g.hidden = true; commit(); } });
    shown.dataset.role = 'dz-group-shown';
    const when = g.when || 'always';
    const whenSel = selectInput({
      label: t('shows'), value: when, settle: null, options: ['always', 'only', 'except'].map((v) => ({ value: v, label: t(`when.${v}`) })),
      onChange: (v) => { g.when = v; commit(); },
    });
    whenSel.dataset.role = 'dz-group-when';
    const programs = Array.isArray(g.programs) ? g.programs : [];
    const choose = btn(programs.length ? t('changeGames') : t('chooseGames'), async () => {
      const next = await pickPrograms({ title: t('gamesFor', { name: g.name }), intro: when === 'except' ? t('exceptIntro') : t('onlyIntro'), chosen: programs });
      if (!next) return;
      if (next.length) g.programs = next; else delete g.programs;
      if (when === 'always' && next.length) g.when = 'only';
      commit();
    }, { sm: true, icon: 'games' });
    choose.dataset.role = 'dz-group-games';
    const listed = when === 'only' || when === 'except';
    const chips = programChips(programs, (p) => { g.programs = programs.filter((q) => q !== p); if (!g.programs.length) delete g.programs; commit(); }, listed ? t('noGameYet') : t('none'));
    return h('div', { class: ['dz-group', st.sel?.group === g.name && 'on'], dataset: { role: 'dz-group', group: g.name } },
      h('div', { class: 'inline grow-first' }, nameIn, shown),
      h('div', { class: 'form' },
        ...formRow(t('shows'), whenSel),
        ...(listed || programs.length ? formRow(when === 'except' ? t('notIn') : t('games'), h('div', { class: 'stack' }, chips, h('div', {}, choose))) : [])),
      h('div', { class: 'inline' },
        h('span', { class: 'muted' }, t('members', { n }), g.hidden ? ` · ${t('hiddenNow')}` : ''),
        btn(t('selectGroup'), () => select({ group: g.name }), { sm: true, ghost: true, disabled: !n }),
        btn(t('deleteGroup'), () => { removeGroup(work, g.name); if (st.sel?.group === g.name) st.sel = null; st.history.cut(); commit(); }, { sm: true, ghost: true, icon: 'trash' })));
  }

  function themePanel() {
    const box = h('div', { class: 'stack' });
    const list = h('div', { class: 'dz-themes', role: 'group', 'aria-label': t('themes') });
    const cur = themeOf(work);
    const swatch = (th, own) => {
      const b = h('button', {
        type: 'button', class: ['dz-theme', work.theme && th.name === cur.name && 'on'], title: t('useTheme', { name: th.name }), dataset: { role: `dz-theme-${th.name}` },
        style: { background: th.background, color: th.text },
        onclick: () => {
          const next = applyTheme(work, th);
          for (const k of Object.keys(work)) if (!(k in next)) delete work[k];
          Object.assign(work, next);
          st.history.cut();
          commit({ structure: true });
        },
      }, h('span', { class: 'dz-theme-dots' }, ...['accent', 'secondary', 'label'].map((r) => h('i', { style: { background: th[r] } }))), h('span', {}, th.name));
      if (!own) return b;
      return h('span', { class: 'dz-theme-own' }, b, iconBtn('x', t('removeTheme', { name: th.name }), async () => {
        try {
          const was = (await loadThemes()).yours || [];
          const yours = was.filter((x) => x.name !== th.name);
          themesLoad = Promise.resolve(await saveKept('/api/lcd/themes', was, yours, themeKey));
          toast(t('themeRemoved'), { kind: 'ok' });
          panel();
        } catch (e) { reportError(e, t('saveThemeFailed')); }
      }));
    };
    loadThemes().then((data) => {
      fill(list, ...(data.themes || []).map((th) => swatch(th, false)),
        (data.yours || []).length ? h('span', { class: 'dz-themes-sub muted' }, t('yours')) : null,
        ...(data.yours || []).map((th) => swatch(th, true)));
    }).catch((e) => fill(list, note(t('themesFailed', { why: e.message }), 'warn')));

    const theme = isObj(work.theme) ? work.theme : null;
    const setTheme = (k, v) => { work.theme = { ...themeOf(work), ...(work.theme || {}), [k]: v }; commit({ quiet: true }); };
    const form = h('div', { class: 'form dz-form' });
    for (const r of ROLES) {
      const f = colorField(cur[r], (v) => setTheme(r, v), { label: t(`role.${r}`) });
      f.dataset.role = `dz-theme-${r}`;
      form.append(...formRow(t(`role.${r}`), f));
    }
    const fontSel = selectInput({ label: t('font'), value: cur.font, settle: null, options: FONTS.map((f) => ({ value: f, label: t(`font.${f}`) })), onChange: (v) => setTheme('font', v) });
    const cornerSel = segmented({ label: t('corners'), value: cur.corners, options: CORNERS.map((c) => ({ value: c, label: t(`corners.${c}`) })), onChange: (v) => setTheme('corners', v) });
    form.append(...formRow(t('font'), fontSel), ...formRow(t('corners'), cornerSel));
    const save = btn(t('saveTheme'), async () => {
      const name2 = await promptDialog({ title: t('saveTheme'), label: t('themeName'), value: theme?.name && !['Candela'].includes(theme.name) ? theme.name : '' });
      if (!name2 || !String(name2).trim()) return;
      try {
        const was = (await loadThemes()).yours || [];
        const mine = { ...themeOf(work), name: String(name2).trim() };
        const yours = [...was.filter((x) => x.name.toLowerCase() !== mine.name.toLowerCase()), mine];
        themesLoad = Promise.resolve(await saveKept('/api/lcd/themes', was, yours, themeKey));
        work.theme = mine;
        commit();
        toast(t('themeSaved', { name: mine.name }), { kind: 'ok' });
      } catch (e) { reportError(e, t('saveThemeFailed')); }
    }, { sm: true, icon: 'palette' });
    save.dataset.role = 'dz-save-theme';
    box.append(h('p', { class: 'help' }, t('themesHelp')), o.lighting?.() ? note(t('litTheme')) : null, list, h('h4', { class: 'dz-what' }, t('thisTheme')), form, h('div', { class: 'inline' }, save),
      h('h4', { class: 'dz-what' }, t('background')), backgroundEditor());
    return box;
  }

  function backgroundEditor() {
    const bg = isObj(work.background) ? work.background : { type: 'solid', color: '#000000' };
    const kind = bg.type === 'image' ? 'picture' : bg.type === 'linear_gradient' || bg.type === 'radial_gradient' ? 'gradient' : 'solid';
    const put = (next) => { work.background = next; commit({ structure: true }); };
    const seg = segmented({
      label: t('background'), value: kind, options: ['solid', 'gradient', 'picture'].map((v) => ({ value: v, label: t(`bg.${v}`) })),
      onChange: (v) => {
        if (v === 'solid') put({ type: 'solid', color: 'background' });
        else if (v === 'gradient') put({ type: 'linear_gradient', angle: 160, stops: [{ pos: 0, color: 'background' }, { pos: 1, color: '#000000' }] });
        else choosePicture({ onPick: (id) => put({ type: 'image', image: id, fit: 'cover', dim: 0.2 }) });
      },
    });
    seg.dataset.role = 'dz-background';
    const form = h('div', { class: 'form dz-form' });
    if (kind === 'solid') form.append(...formRow(t('colour'), fieldColor(bg, 'color', t('colour'), { unset: 'background' })));
    if (kind === 'gradient' && Array.isArray(bg.stops) && bg.stops.length) {
      const ends = [bg.stops[0], bg.stops.at(-1)];
      form.append(...formRow(t('firstColour'), fieldColor(ends[0], 'color', t('firstColour'))), ...formRow(t('lastColour'), fieldColor(ends[1], 'color', t('lastColour'))));
      if (bg.type === 'linear_gradient') form.append(...formRow(t('angle'), numField(bg, 'angle', t('angle'), { min: -360, max: 360, step: 15 })));
    }
    if (kind === 'picture') {
      form.append(...formRow(t('picture'), pictureButton({ id: bg.image, empty: t('noPicture'), onClick: () => choosePicture({ current: bg.image, onPick: (id) => { bg.image = id; commit({ structure: true }); } }) })));
      const dim = fader({ value: num(bg.dim), min: 0, max: 0.9, step: 0.05, percent: true, label: t('dim'), onInput: () => {}, onCommit: (v) => { bg.dim = v; commit({ quiet: true }); } });
      form.append(...formRow(t('dim'), dim.el));
    }
    return h('div', { class: 'stack' }, seg, form);
  }

  loadPrograms().catch(() => null);
  draw();
  panel();
  return {
    el: sec,
    /** Draws again after another part of the card changed the layout (a value, a picture): a step of its own in the history. */
    refresh() { seen(); draw(); if (!sec.contains(document.activeElement) || !side.contains(document.activeElement)) panel(); },
    /** The lighting's colours changed: only the drawing. */
    recolour() { draw(); },
    /** Held (true) while the layout as JSON has changes not applied, or free again. @param {boolean} on */
    hold(on) {
      heldNote.hidden = !on;
      for (const x of [tools, body, helpEl]) { x.inert = on; x.classList.toggle('lcd-held', on); }
    },
  };
}

/** A value's name short enough for a number's label: "CPU temperature", "Board power". */
function shortTitle(it) {
  const s0 = String(it.title || it.name || '').split(/[(,:]/)[0].trim();
  return s0.length > 22 ? `${s0.slice(0, 21)}…` : s0;
}

function kindIcon(kind) {
  return { ring: 'pulse', bar: 'row-h', value: 'tag', text: 'edit', sparkline: 'sensors', image: 'image', clock: 'moon', circle: 'target', rect: 'layout', particles: 'effects' }[kind] || 'layout';
}
