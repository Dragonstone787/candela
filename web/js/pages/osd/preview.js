// The On-screen display page's preview (pages/osd.js): the centre of the page.
// A bar on top ("Preview as", the screen, the zoom with Layer and Fit, the
// backdrop), then one view of the screen that zooms from the whole screen to
// four times real size (one pixel of the screen on one pixel of this one), with
// the wheel or a pinch around the pointer, the buttons or the keys. Every layer
// and group is drawn by the service as the overlay draws it (live values); one
// drags to move it. Zoomed in, the backdrop drags to look around, and a map of
// the whole screen sits in the corner that hides least. The geometry is in
// lib/osd.js.
//
// "Layer" (the default, remembered): selecting a layer or group zooms so it
// reads (layerZoom); one place decides when (LayerFocus in lib/osd.js), so the
// zoom lands once and on what is selected, whatever else changes meanwhile
// (its picture arriving late, another client's save, the stage's size). The
// user's own zoom or look-around wins until something is chosen again. "Fit"
// shows the whole screen and leaves the view to the user.

import { debounce, uid } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import { pinchable } from '../../lib/pinch.js';
import { screenName as shownScreen } from '../../lib/reading-names.js';
import {
  ANCHORS, LAYER_KINDS, ZOOM_MAX, LayerFocus, clampZoom, edgePull, fitZoom, groupIdOf, hasProgram, inView, layerName, layerRect, layerZoom, mapCorner,
  mapScale, monitorOf, namedPrograms, parseParts, placeAt, placeView, placeables, programName, realZoom, restoredView, savedView, screenScale,
  seenPart, stepZoom, toView, viewAround, viewCentredOn, viewShowing, wheelZoom, zoomAround, zoomText, zoomedIn,
} from '../../lib/osd.js';
import { knownGames } from '../../editors/program-picker.js';
import { btn, fill, h, iconBtn, leaveField, reducedMotion, storage } from '../../core.js';
import { LivePicture } from '../../live-picture.js';
import { setActions } from '../../kit/menu.js';
import '../../kit/help.js';

/** The words it shows, in one place for translations. */
const t = messages('osd.preview', {
  preview: 'Preview',
  previewAs: 'Preview as',
  previewAsTitle: 'Every layer that is on, or only what one game gets',
  everyLayer: 'Every layer',
  asIn: 'As in {name}',
  asInFront: 'As in {name} (in front)',
  anyOther: 'As in any other program',
  screen: '{name} · {width} × {height}',
  defaultScreen: 'A 1920 × 1080 screen',
  about: 'About the preview',
  help: 'Drawn by Candela as it shows over a game, with the values now. Drag a layer to move it; it keeps its distance from the nearest edges. Layer zooms to the selected layer so it reads; Fit shows the whole screen. Zoom with the wheel, a pinch or the buttons (keys: + and −, 0 for the whole screen, 1 for real size, L for the layer); zoomed in, drag the backdrop or hold Space and drag to look around. Escape on the backdrop lets go of the selection. Layers that show on a change are drawn as they would look.',
  zoom: 'Zoom',
  zoomOut: 'Zoom out',
  zoomOutTitle: 'Zoom out (−)',
  zoomIn: 'Zoom in',
  zoomInTitle: 'Zoom in (+)',
  layer: 'Layer',
  layerLabel: 'Zoom to the selected layer',
  layerTitle: 'Zoom to the selected layer (L)',
  fit: 'Fit',
  fitLabel: 'Fit the whole screen',
  fitTitle: 'The whole screen (0)',
  realLabel: 'Real size',
  realTitle: 'Real size, one pixel of the screen on one of yours (1)',
  bright: 'Bright scene',
  brightTitle: 'Backdrop: bright scene',
  darkTitle: 'Backdrop: dark scene',
  zoomSay: 'Zoom {zoom}',
  stage: 'Preview of the screen at {zoom} of real size: drag a layer to move it. Plus and minus zoom, 0 shows the whole screen, 1 real size, L the selected layer.',
  stageZoomed: 'Preview of the screen at {zoom} of real size, zoomed in: drag a layer to move it. Plus and minus zoom, 0 shows the whole screen, 1 real size, L the selected layer; drag or the arrow keys look around.',
  map: 'Map',
  mapName: 'Map of the whole screen',
  zoomable: 'zoomable preview',
  mapRole: 'map',
  mapHint: 'Click or drag to look there. The arrow keys move the view, Shift further; Home goes to the selected layer.',
  hideMap: 'Hide the map',
  showMap: 'Show the map of the whole screen',
  group: 'Group',
  layerName: '{name}: drag or use the arrow keys to move it',
  layerNameOff: '{name} (off): drag or use the arrow keys to move it',
  groupName: 'Group {name}: drag or use the arrow keys to move it',
  groupNameOff: 'Group {name} (off): drag or use the arrow keys to move it',
});

/** The screen the preview stands for when the service lists no monitor. */
const DEFAULT_SCREEN = { width: 1920, height: 1080 };
/** "Layer" or "Fit", kept. */
const MODE_KEY = 'osd.zoom-mode';
/** The zoom and where it looks, kept per screen. */
const ZOOM_KEY = 'osd.preview-zoom';
/** At most this many screens' views are kept. */
const ZOOM_KEEP = 8;
/** How far a zoomed view may look past the screen's edges (CSS pixels), so an edge shows as one. */
const EDGE_MARGIN = 12;
/** A layer dragged this close to the stage's edge (CSS pixels) takes a zoomed view along… */
const PULL_ZONE = 40;
/** …at up to this many CSS pixels a second. */
const PULL_SPEED = 900;
/** The map at most: CSS pixels, and its share of the stage. */
const MAP_MAX = { width: 220, height: 110, share: 0.4 };
/** The map's distance from the stage's edges, as in the style sheet. */
const MAP_GAP = 10;
/** How long a zoom from the buttons or keys glides (ms). */
const GLIDE_MS = 180;

/**
 * The preview. `ctx` is the page's (pages/osd.js): its data, the selection,
 * saving, and the menus of a layer.
 * @param {any} ctx
 */
export function createPreview(ctx) {
  const { signal } = ctx;
  // The two views' keys of earlier versions: the zoom replaces them.
  storage.remove('osd.preview-view');
  storage.remove('osd.preview-map');
  storage.remove('osd.studio-focus');

  const stage = h('div', { class: 'osdp-stage', 'data-scene': 'dark', tabindex: '0', role: 'group', 'aria-roledescription': t('zoomable') });
  /** The screen's area: the backdrop and the layers, sized and moved for the view. */
  const screenEl = h('div', { class: 'osdp-screen' });
  const screenName = h('span', { class: 'osds-screen-name' });

  const zoomOutBtn = iconBtn('zoomout', t('zoomOut'), () => zoomStep(-1), { title: t('zoomOutTitle') });
  const zoomInBtn = iconBtn('zoomin', t('zoomIn'), () => zoomStep(1), { title: t('zoomInTitle') });
  const zoomLevel = h('output', { class: 'osdp-zoom-level', 'aria-label': t('zoom') }, '100 %');
  const focus = new LayerFocus(storage.get(MODE_KEY, 'layer') !== 'fit');
  const layerBtn = btn(t('layer'), () => setMode(true), { sm: true, ghost: true, title: t('layerTitle') });
  const fitBtn = btn(t('fit'), () => setMode(false), { sm: true, ghost: true, title: t('fitTitle') });
  const realBtn = btn('100 %', () => zoomReal(), { sm: true, ghost: true, title: t('realTitle') }); // i18n-ignore
  layerBtn.setAttribute('aria-label', t('layerLabel'));
  fitBtn.setAttribute('aria-label', t('fitLabel'));
  realBtn.setAttribute('aria-label', t('realLabel'));
  const zoomBar = h('div', { class: 'tool-group osdp-zoom', role: 'group', 'aria-label': t('zoom') }, zoomOutBtn, zoomLevel, zoomInBtn, layerBtn, fitBtn, realBtn);
  // The backdrop: one button that flips between a dark and a bright scene.
  const sceneBtn = iconBtn('sun', t('bright'), () => {
    const bright = stage.dataset.scene !== 'bright';
    stage.dataset.scene = bright ? 'bright' : 'dark';
    sceneBtn.setAttribute('aria-pressed', String(bright));
    sceneBtn.title = bright ? t('brightTitle') : t('darkTitle');
  }, { title: t('darkTitle') });
  sceneBtn.setAttribute('aria-pressed', 'false');
  /** Says the zoom to screen readers once it settles. */
  const zoomSay = h('span', { class: 'vh', 'aria-live': 'polite' });

  // "Preview as": every layer, or what one game gets (the programs the groups and layers name, and the one in front).
  const previewAsSel = h('select', { 'aria-label': t('previewAs'), class: 'osdp-as', title: t('previewAsTitle') });
  previewAsSel.addEventListener('change', () => {
    const v = previewAsSel.value;
    ctx.setPreviewAs(v === '*' ? undefined : v === '-' ? '' : v);
    renderStage();
    refreshPictures();
  });
  function renderPreviewAs() {
    const named = namedPrograms(ctx.settings());
    const front = ctx.data()?.foreground?.process;
    const previewAs = ctx.previewAs();
    if (front && !hasProgram(named, front)) named.push(front);
    if (previewAs && !hasProgram(named, previewAs)) named.push(previewAs);
    const games = knownGames();
    const key = JSON.stringify([named, games.length, previewAs, front]);
    if (previewAsSel.dataset.key === key) return;
    previewAsSel.dataset.key = key;
    fill(previewAsSel,
      h('option', { value: '*' }, t('everyLayer')),
      ...named.map((p) => h('option', { value: p }, t(front && hasProgram([front], p) ? 'asInFront' : 'asIn', { name: programName(p, games) }))),
      h('option', { value: '-' }, t('anyOther')));
    previewAsSel.value = previewAs === undefined ? '*' : previewAs === '' ? '-' : (named.find((p) => hasProgram([p], previewAs)) || '*');
  }

  const bar = h('div', { class: 'osds-bar' },
    previewAsSel, h('cd-help', { label: t('about'), text: t('help') }), screenName,
    h('span', { class: 'osds-spacer' }), zoomBar, sceneBtn);
  const el = h('section', { class: 'osds-centre osdp-preview', 'aria-label': t('preview') }, bar, stage, zoomSay);

  // The map: the whole screen, every drawn layer as a box and the view's part as a frame.
  let mapOpen = storage.get('osd.preview-map-open', false) === true;
  const mapHint = h('span', { class: 'vh', id: uid('osdmap') }, t('mapHint'));
  const mapFrame = h('div', { class: 'osdp-map-view' });
  const mapScreen = h('div', { class: 'osdp-map-screen', tabindex: '0', role: 'group', 'aria-roledescription': t('mapRole'), 'aria-label': t('mapName'), 'aria-describedby': mapHint.id }, mapFrame);
  const mapHide = iconBtn('x', t('hideMap'), () => setMap(false), { class: 'osdp-map-hide' });
  const mapShow = btn(t('map'), () => setMap(true), { sm: true, icon: 'k-display', class: 'osdp-map-show', title: t('showMap') });
  const mapEl = h('div', { class: 'osdp-map', hidden: true, dataset: { corner: 'bottom_left', open: String(mapOpen) } },
    h('div', { class: 'osdp-map-head' }, h('span', {}, t('map')), mapHide), mapScreen, mapHint, mapShow);
  stage.append(screenEl, mapEl);

  /** Each drawn layer: its element, picture and box on the map. */
  const drawn = new Map();
  let pictureGen = 0;
  let built = false;
  /**
   * The view now: `k` CSS pixels per screen pixel, the screen's point at the
   * stage's top-left corner, and how much of the screen the stage holds (screen
   * pixels).
   */
  let view = { k: 0, x: 0, y: 0, width: 0, height: 0 };
  /** The zoom that fits the whole screen, and real size (CSS pixels per screen pixel). */
  let fit = 0;
  let real = 1;
  /** The view shows the whole screen, and keeps doing so as the stage changes size. */
  let atFit = true;
  /** The screen the view is of: another one brings back its own view. */
  let screenKey = '';
  /** The selected layer and its place as last shown: a change brings it into a zoomed view. */
  let followId = '';
  let followKey = '';
  /** A drag in the preview is under way: the map keeps its corner, the view stays where the drag puts it. */
  let dragging = false;
  /** The drag under way, which a pinch cancels. */
  let activeDrag = null;
  let glideFrame = 0;
  let spaceHeld = false;
  let hovering = false;
  /** When the wheel last zoomed: its momentum doesn't scroll the page at the end. */
  let wheelAt = 0;

  const settings = () => ctx.settings();
  const placed = (key) => ctx.placed(key);
  const selectedKey = () => ctx.selectedKey();

  /** The screen the selected layer or group goes on (its monitor, else the primary one). */
  function screen() {
    const mons = Array.isArray(ctx.data()?.monitors) ? ctx.data().monitors : [];
    const l = placed(selectedKey());
    const m = monitorOf(l?.monitor, mons) || mons.find((x) => x.primary) || mons[0];
    if (m && m.width > 0 && m.height > 0) return { id: m.id, width: m.width, height: m.height, scale: m.scale, name: t('screen', { name: shownScreen(m.name || m.id), width: m.width, height: m.height }) };
    return { ...DEFAULT_SCREEN, name: t('defaultScreen') };
  }
  const stageSize = () => ({ width: stage.clientWidth, height: stage.clientHeight });
  const zoomed = () => zoomedIn(view.k, fit);
  const margin = () => EDGE_MARGIN;

  /** What the preview draws: free layers and groups (for "Preview as": those that show over it). */
  const stageItems = () => placeables(settings(), ctx.previewAs()).filter((p) => (p.kind === 'group' || LAYER_KINDS[p.item.kind]));
  /** Whether a drawn item is on: a layer that is, a group that is with a layer that is. */
  const itemOn = (p) => (p.kind === 'group' ? p.item.enabled !== false && p.members.some((m) => m.enabled) : !!p.item.enabled);

  function renderStage() {
    const sel = selectedKey();
    // The selection as the page has it now: a key that changed under it is zoomed to (LayerFocus).
    focus.seen(sel);
    const group = ctx.group();
    const want = stageItems().filter((p) => itemOn(p) || p.key === sel || (p.kind === 'group' && (!p.members.length || group?.id === p.item.id)));
    for (const [key, d] of drawn) if (!want.some((p) => p.key === key)) { d.el.remove(); d.box.remove(); d.picture.clear(); drawn.delete(key); }
    for (const p of want) {
      let d = drawn.get(p.key);
      if (!d) {
        // On a canvas: a new picture comes every second, and an <img> keeps every one it showed.
        const picture = new LivePicture();
        const mark = h('div', { class: 'osdp-part', hidden: true });
        const el = h('div', { class: ['osdp-layer', p.kind === 'group' && 'group'], tabindex: '0', role: 'button', dataset: { id: p.key } }, picture.el, mark);
        const key = p.key;
        el.addEventListener('pointerdown', (e) => dragLayer(e, key));
        el.addEventListener('keydown', (e) => nudge(e, key));
        // Focused, it is selected and brought into a zoomed view (also when it was selected already).
        el.addEventListener('focus', () => { if (selectedKey() !== key) ctx.select(key); else { followId = ''; follow(); } });
        // Its context menu: the layer's or the group's, as in the list.
        setActions(el, ctx.menuOf(key));
        const box = h('div', { class: 'osdp-map-layer' });
        d = { el, picture, mark, box, size: null, parts: [], dragging: false, pos: null, kind: p.kind };
        drawn.set(p.key, d);
        screenEl.append(el);
        mapScreen.insertBefore(box, mapFrame);
      }
      const on = itemOn(p);
      const name = p.kind === 'group' ? p.item.name || t('group') : layerName(p.item);
      d.el.classList.toggle('selected', p.key === sel);
      d.el.classList.toggle('off', !on);
      d.box.classList.toggle('selected', p.key === sel);
      d.box.classList.toggle('off', !on);
      d.el.setAttribute('aria-label', t(p.kind === 'group' ? (on ? 'groupName' : 'groupNameOff') : (on ? 'layerName' : 'layerNameOff'), { name }));
      d.el.style.opacity = String(on ? (typeof p.item.opacity === 'number' ? p.item.opacity : 1) : 0.45);
      markPart(d);
    }
    paint();
  }

  /** Outlines the selected layer, or sub-group, inside its group's picture. */
  function markPart(d) {
    const sel = ctx.selected();
    const part = d.kind === 'group' && sel && (ctx.layer() || ctx.group()) ? d.parts.find((x) => x.id === sel) : null;
    d.mark.hidden = !part || !d.size;
    if (d.mark.hidden) return;
    Object.assign(d.mark.style, {
      left: `${(part.x / d.size.width) * 100}%`, top: `${(part.y / d.size.height) * 100}%`,
      width: `${(part.width / d.size.width) * 100}%`, height: `${(part.height / d.size.height) * 100}%`,
    });
  }

  /** The selected layer (or its group, or the selected group) on the screen (its size guessed until its picture came), else the screen's middle. */
  function selectedRect(scr) {
    const key = selectedKey();
    const l = placed(key);
    if (!l) return { x: scr.width / 2, y: scr.height / 2, width: 0, height: 0 };
    return layerRect(l, drawn.get(key)?.size || { width: 200, height: 100 }, scr);
  }

  /** Sets the view (kept on the screen) and its derived size. */
  function setViewTo(next) {
    const size = stageSize();
    const v = placeView(next, size, screen(), margin());
    view = { ...v, width: size.width / v.k, height: size.height / v.k };
  }

  /** Works out the view for the stage's size and the screen: false before the stage has a size. */
  function layoutView() {
    const scr = screen();
    const size = stageSize();
    if (!(size.width > 0 && size.height > 0)) return false;
    fit = fitZoom(size, scr);
    real = realZoom(window.devicePixelRatio || 1);
    const key = `${scr.id || ''}|${scr.width}x${scr.height}@${screenScale(scr)}`;
    if (key !== screenKey) {
      const first = !screenKey;
      screenKey = key;
      const saved = storage.get(ZOOM_KEY, {})?.[key];
      const back = restoredView(saved, fit, size, scr, real, margin());
      atFit = !back;
      setViewTo(back || { k: fit, x: 0, y: 0 });
      // Another screen: with "Layer" on, the selection is zoomed to on it.
      if (!first) focus.chose(selectedKey());
      return true;
    }
    // A glide under way lands where it was going; its end decides whether the view fits.
    if (glideFrame && view.k > 0) return true;
    if (atFit || !(view.k > 0)) setViewTo({ k: fit, x: 0, y: 0 });
    else {
      // Another size keeps the middle of the view where it was.
      const k = clampZoom(view.k, fit, real);
      atFit = !zoomedIn(k, fit);
      setViewTo(atFit ? { k: fit, x: 0, y: 0 } : viewCentredOn(k, { x: view.x + view.width / 2, y: view.y + view.height / 2 }, size, scr, margin()));
    }
    return true;
  }

  /** Sizes and moves the screen's area, the layers and the map for the view. */
  function applyView() {
    const scr = screen();
    Object.assign(screenEl.style, {
      width: `${scr.width * view.k}px`,
      height: `${scr.height * view.k}px`,
      transform: `translate(${-view.x * view.k}px, ${-view.y * view.k}px)`,
    });
    stage.dataset.zoomed = String(zoomed());
    for (const [key, d] of drawn) {
      const l = placed(key);
      if (l) placeLayer(l, d);
    }
    paintMap();
    paintZoom();
  }

  /** The zoom controls and what the stage says. */
  function paintZoom() {
    const text = zoomText(view.k, real);
    zoomLevel.textContent = text;
    const max = Math.max(fit, real * ZOOM_MAX);
    zoomOutBtn.disabled = !zoomed();
    zoomInBtn.disabled = view.k >= max * 0.999;
    layerBtn.setAttribute('aria-pressed', String(focus.on));
    fitBtn.setAttribute('aria-pressed', String(!focus.on));
    layerBtn.disabled = !placed(selectedKey());
    realBtn.setAttribute('aria-pressed', String(Math.abs(view.k - real) < real * 0.005));
    stage.dataset.fit = String(!zoomed());
    const name = screen().name;
    if (screenName.textContent !== name) { screenName.textContent = name; screenName.title = name; }
    stage.setAttribute('aria-label', t(zoomed() ? 'stageZoomed' : 'stage', { zoom: text }));
    sayZoom(text);
  }
  let saidZoom = '';
  const sayZoom = debounce((text) => { if (text !== saidZoom && built) { saidZoom = text; zoomSay.textContent = t('zoomSay', { zoom: text }); } }, 500);

  /** Lays the preview out: the view, every drawn layer, the map, and the zoom controls; then a zoom that waits. */
  function paint() {
    if (!layoutView()) return;
    applyView();
    tryFocus();
    follow();
  }

  /** Keeps this screen's view for the next visit. */
  const remember = debounce(() => {
    if (!screenKey || !(view.k > 0)) return;
    const all = storage.get(ZOOM_KEY, {});
    const keep = all && typeof all === 'object' && !Array.isArray(all) ? all : {};
    delete keep[screenKey];
    keep[screenKey] = savedView(view, atFit, stageSize(), screen(), real);
    const keys = Object.keys(keep);
    for (const k of keys.slice(0, Math.max(0, keys.length - ZOOM_KEEP))) delete keep[k];
    storage.set(ZOOM_KEY, keep);
  }, 300);
  /** New pictures for a new zoom, once it settles. */
  const picturesSoon = debounce(() => refreshPictures(), 200);

  /**
   * Moves and zooms the view (kept on the screen): at once, or gliding briefly
   * (not with reduced motion). A move the user made (`auto` false) wins over the
   * zoom to the selection until something is chosen again.
   */
  function moveView(next, { glide = false, auto = false } = {}) {
    if (!auto) focus.moved(selectedKey());
    cancelAnimationFrame(glideFrame);
    glideFrame = 0;
    const size = stageSize();
    const target = placeView(next, size, screen(), margin());
    const zoomChanged = Math.abs(target.k - view.k) > 1e-9;
    atFit = !zoomedIn(target.k, fit);
    const done = () => { glideFrame = 0; atFit = !zoomedIn(view.k, fit); applyView(); remember(); if (zoomChanged) picturesSoon(); };
    if (!glide || reducedMotion() || !(view.k > 0)) {
      setViewTo(target);
      done();
      return;
    }
    // Zooming glides in the zoom's own terms (its logarithm), with the middle of the view moving along.
    const from = { ...view };
    const fromMid = { x: from.x + from.width / 2, y: from.y + from.height / 2 };
    const toMid = { x: target.x + size.width / target.k / 2, y: target.y + size.height / target.k / 2 };
    const start = performance.now();
    const step = (time) => {
      const p = Math.min(1, (time - start) / GLIDE_MS);
      const e = 1 - (1 - p) ** 3;
      const k = from.k * (target.k / from.k) ** e;
      const mid = { x: fromMid.x + (toMid.x - fromMid.x) * e, y: fromMid.y + (toMid.y - fromMid.y) * e };
      setViewTo(p < 1 ? { k, x: mid.x - size.width / k / 2, y: mid.y - size.height / k / 2 } : target);
      applyView();
      if (p < 1) glideFrame = requestAnimationFrame(step);
      else done();
    };
    glideFrame = requestAnimationFrame(step);
  }
  /** A point of the stage (CSS pixels from its top-left corner) of a pointer event. */
  const stagePoint = (e) => { const r = stage.getBoundingClientRect(); return { x: e.clientX - r.left - stage.clientLeft, y: e.clientY - r.top - stage.clientTop }; };
  const stageMiddle = () => ({ x: stage.clientWidth / 2, y: stage.clientHeight / 2 });
  /** Zooms to `k` around a point of the stage (its middle by default). */
  function zoomTo(k, at = stageMiddle(), opts = {}) {
    const next = clampZoom(k, fit, real);
    moveView(zoomAround(view, next, at, stageSize(), screen(), margin()), opts);
  }
  /** The next stop in or out, around the middle. */
  function zoomStep(dir) { zoomTo(stepZoom(view.k, dir, fit, real), stageMiddle(), { glide: true }); }
  /** The whole screen. */
  function zoomFit(opts = {}) { moveView({ k: fit, x: 0, y: 0 }, opts); }
  /** Real size, around the selected layer. */
  function zoomReal() {
    const scr = screen();
    const r = selectedRect(scr);
    moveView(viewCentredOn(clampZoom(real, fit, real), { x: r.x + r.width / 2, y: r.y + r.height / 2 }, stageSize(), scr, margin()), { glide: true });
  }

  /** "Layer" (true) or "Fit": kept; Layer zooms to the selection now, Fit shows the whole screen. */
  function setMode(on) {
    storage.set(MODE_KEY, on ? 'layer' : 'fit');
    focus.setMode(on, selectedKey());
    if (on) {
      if (!placed(selectedKey())) zoomFit({ glide: true, auto: true });
      tryFocus({ glide: true });
    } else zoomFit({ glide: true, auto: true });
    paintZoom();
  }

  /**
   * Zooms to the selected layer or group when LayerFocus says so: once its
   * picture's size is known, the stage laid out, and no drag under way. With
   * nothing selected, "Layer" shows the whole screen.
   */
  function tryFocus({ glide = true } = {}) {
    const key = selectedKey();
    const d = key ? drawn.get(key) : null;
    const l = key ? placed(key) : null;
    if (!focus.take(key, !!(l && d?.size && view.k > 0 && !dragging))) return;
    const scr = screen();
    const r = layerRect(l, d.size, scr);
    const size = stageSize();
    const k = layerZoom(r, size, fit, real);
    followId = key;
    followKey = JSON.stringify([l.anchor, l.offset, l.scale, scr.width, scr.height, screenScale(scr)]);
    moveView(viewCentredOn(k, { x: r.x + r.width / 2, y: r.y + r.height / 2 }, size, scr, margin()), { glide, auto: true });
  }

  /** Whether a layer no longer fits the view the zoom gave it: past its edge, or far smaller than it could be (it has other items now). */
  const misfits = (r) => !inView(r, view) || layerZoom(r, stageSize(), fit, real) > view.k * 1.5;

  /**
   * Brings the selected layer into a zoomed view when it, its place or the screen
   * changed: another layer is centred, a moved one followed only as far as needed.
   */
  function follow() {
    const sel = selectedKey();
    const l = placed(sel);
    const d = l && drawn.get(sel);
    if (!l || !d?.size) return;
    const scr = screen();
    const key = JSON.stringify([l.anchor, l.offset, l.scale, scr.width, scr.height, screenScale(scr)]);
    if (followId === sel && followKey === key) return;
    const same = followId === sel;
    followId = sel;
    followKey = key;
    if (!zoomed() || dragging || focus.want) return;
    const r = layerRect(l, d.size, scr);
    if (inView(r, view)) return;
    const m = EDGE_MARGIN / view.k;
    const next = same ? viewShowing(view, r, scr, 24 / view.k, m) : viewAround(r, view, scr, m);
    moveView({ k: view.k, x: next.x, y: next.y }, { glide: true, auto: true });
  }

  /** Moves a zoomed view to look at another part of the screen. */
  function panTo(x, y, opts = {}) {
    if (!zoomed()) return;
    moveView({ k: view.k, x, y }, opts);
  }

  /** Draws the map: each drawn layer as a box and the view's part as a frame, in the corner that hides least. Only while zoomed in. */
  function paintMap() {
    const show = zoomed();
    mapEl.hidden = !show;
    if (!show) return;
    mapEl.dataset.open = String(mapOpen);
    const scr = screen();
    const m = mapScale(scr, { width: Math.min(MAP_MAX.width, stage.clientWidth * MAP_MAX.share), height: Math.min(MAP_MAX.height, stage.clientHeight * MAP_MAX.share) });
    Object.assign(mapScreen.style, { width: `${Math.round(scr.width * m)}px`, height: `${Math.round(scr.height * m)}px` });
    const others = [];
    let mine = null;
    const sel = selectedKey();
    for (const [key, d] of drawn) {
      const l = placed(key);
      d.box.hidden = !l || !d.size;
      if (d.box.hidden) continue;
      const r = layerRect(l, d.size, scr);
      if (d.pos) Object.assign(r, d.pos);
      Object.assign(d.box.style, { left: `${r.x * m}px`, top: `${r.y * m}px`, width: `${Math.max(3, r.width * m)}px`, height: `${Math.max(2, r.height * m)}px` });
      const inv = { ...toView(r, view, view.k), width: r.width * view.k, height: r.height * view.k };
      if (key === sel) mine = inv; else others.push(inv);
    }
    const seen = seenPart(view, scr);
    Object.assign(mapFrame.style, { transform: `translate(${seen.x * m}px, ${seen.y * m}px)`, width: `${seen.width * m}px`, height: `${seen.height * m}px` });
    if (!dragging) {
      mapEl.dataset.corner = mapCorner({ width: stage.clientWidth, height: stage.clientHeight }, { width: mapEl.offsetWidth + MAP_GAP, height: mapEl.offsetHeight + MAP_GAP }, mine, others);
    }
  }

  function setMap(open) {
    mapOpen = open;
    storage.set('osd.preview-map-open', open);
    paintMap();
    (open ? mapScreen : mapShow).focus({ preventScroll: true });
  }

  /** Puts a drawn layer where the overlay would, at the view's scale (a dragged one stays where the drag put it). */
  function placeLayer(l, d) {
    if (!d.size) { d.el.hidden = true; return; }
    d.el.hidden = false;
    const r = layerRect(l, d.size, screen());
    if (d.dragging && d.pos) Object.assign(r, d.pos);
    const k = view.k;
    Object.assign(d.el.style, { left: `${r.x * k}px`, top: `${r.y * k}px`, width: `${r.width * k}px`, height: `${r.height * k}px` });
  }

  /** Fetches every drawn layer's picture again (values change, settings changed, another zoom). */
  async function refreshPictures() {
    if (!built || !stage.isConnected || !(view.k > 0)) return;
    const gen = ++pictureGen;
    // A pixel of the picture on a pixel of this screen: the view's scale, its pixel ratio and the monitor's display scaling.
    const scale = Math.min(4, Math.max(0.25, view.k * (window.devicePixelRatio || 1) * screenScale(screen())));
    const previewAs = ctx.previewAs();
    await Promise.all([...drawn.entries()].map(async ([key, d]) => {
      try {
        const gid = groupIdOf(key);
        const as = previewAs === undefined ? '' : `&program=${encodeURIComponent(previewAs || '-')}`;
        const url0 = gid === null
          ? `/api/osd/layers/${encodeURIComponent(key)}/picture?scale=${scale.toFixed(3)}`
          : `/api/osd/groups/${encodeURIComponent(gid)}/picture?scale=${scale.toFixed(3)}${as}`;
        const res = await fetch(url0, { cache: 'no-store' });
        if (!res.ok || gen !== pictureGen || signal.aborted) return;
        const [w, hh] = String(res.headers.get('x-candela-size') || '').split('x').map(Number);
        const blob = await res.blob();
        if (gen !== pictureGen || signal.aborted || drawn.get(key) !== d) return;
        d.parts = parseParts(res.headers.get('x-candela-parts'));
        const resized = w > 0 && hh > 0 && (d.size?.width !== w || d.size?.height !== hh);
        const known = !!d.size;
        if (resized) d.size = { width: w, height: hh };
        markPart(d);
        const l = placed(key);
        if (resized && known && l && key === selectedKey() && misfits(layerRect(l, d.size, screen()))) focus.resized(key);
        // A new size moves the map's box (and a zoom waiting for it lands).
        if (resized) paint(); else if (l) placeLayer(l, d);
        // In its place, so it is kept as big as it shows there.
        await d.picture.show(blob);
      } catch { /* the next round tries again */ }
    }));
  }
  let paintFrame = 0;
  let stageWas = '';
  // In the next frame: changing the stage's size in the observer's own callback would loop.
  // Another size of the stage places a view the zoom placed again.
  new ResizeObserver(() => {
    if (paintFrame) return;
    paintFrame = requestAnimationFrame(() => {
      paintFrame = 0;
      const now = `${stage.clientWidth}x${stage.clientHeight}`;
      if (stageWas && now !== stageWas) focus.resized(selectedKey());
      stageWas = now;
      paint();
    });
  }).observe(stage);
  // Another pixel ratio (the browser's zoom, another monitor): another real size, and pictures for it.
  const watchRatio = () => matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`)
    .addEventListener('change', () => { paint(); refreshPictures(); watchRatio(); }, { once: true, signal });
  watchRatio();
  signal.addEventListener('abort', () => {
    cancelAnimationFrame(paintFrame);
    cancelAnimationFrame(glideFrame);
    for (const d of drawn.values()) d.picture.clear();
  });

  /**
   * Drags a layer in the preview; its new place is saved on release. Zoomed in,
   * the view moves along while the pointer is near or past the stage's edge.
   */
  function dragLayer(ev, id) {
    if (ev.button !== 0 || spaceHeld) return;
    const d = drawn.get(id);
    const l = placed(id);
    if (!d || !l || !d.size) return;
    ev.preventDefault();
    ev.stopPropagation();
    dragging = true;
    // In a group, the layer under the pointer is selected (a sub-group's, else the
    // sub-group: its part comes before its layers'); the drag moves the whole group.
    const box0 = d.el.getBoundingClientRect();
    const at = { x: ((ev.clientX - box0.left) / box0.width) * d.size.width, y: ((ev.clientY - box0.top) / box0.height) * d.size.height };
    const hit = d.kind === 'group' ? d.parts.findLast((p) => at.x >= p.x && at.x < p.x + p.width && at.y >= p.y && at.y < p.y + p.height) : null;
    const pick = hit ? hit.id : id;
    // Picked here, the view stays where it is: the layer is under the pointer already.
    leaveField();
    if (ctx.selected() !== pick) ctx.select(pick, { zoom: false });
    d.el.focus({ preventScroll: true });
    const scr = screen();
    const start = layerRect(l, d.size, scr);
    const sx = ev.clientX, sy = ev.clientY;
    const v0 = { x: view.x, y: view.y, k: view.k };
    let px = sx, py = sy;
    let pos = { x: start.x, y: start.y };
    let moved = false;
    let raf = 0;
    let last = 0;
    // What the view still has to move by, below a pixel.
    const carry = { x: 0, y: 0 };
    const life = new AbortController();
    d.dragging = true;
    d.el.classList.add('dragging');
    const place = () => {
      const k = view.k;
      // The screen's point under the pointer now, less where on the layer it took hold
      // (the view may have moved or zoomed since).
      const box = stage.getBoundingClientRect();
      let x = start.x + (view.x + (px - box.left) / k) - (v0.x + (sx - box.left) / v0.k);
      let y = start.y + (view.y + (py - box.top) / k) - (v0.y + (sy - box.top) / v0.k);
      if (zoomed()) {
        // It stays in the view, its outline too: at the edge the view moves along instead.
        // A layer bigger than the view just follows the pointer.
        const inset = 6 / k;
        const keep = (p, from, room, len) => (len + 2 * inset <= room ? Math.min(Math.max(p, from + inset), from + room - inset - len) : p);
        x = keep(x, view.x, view.width, start.width);
        y = keep(y, view.y, view.height, start.height);
      }
      pos = {
        x: Math.round(Math.min(Math.max(x, 0), scr.width - start.width)),
        y: Math.round(Math.min(Math.max(y, 0), scr.height - start.height)),
      };
      d.pos = pos;
      Object.assign(d.el.style, { left: `${pos.x * k}px`, top: `${pos.y * k}px` });
      paintMap();
    };
    // Near the stage's edge a zoomed view moves along, the faster the nearer (or further past) the pointer.
    const pull = (time) => {
      raf = 0;
      if (!zoomed()) return;
      const r = stage.getBoundingClientRect();
      const fx = edgePull(px - r.left, r.width, PULL_ZONE);
      const fy = edgePull(py - r.top, r.height, PULL_ZONE);
      if (!fx && !fy) { last = 0; return; }
      const dt = last ? Math.min(0.05, (time - last) / 1000) : 1 / 60;
      last = time;
      carry.x += (fx * PULL_SPEED * dt) / view.k;
      carry.y += (fy * PULL_SPEED * dt) / view.k;
      const step = { x: Math.trunc(carry.x), y: Math.trunc(carry.y) };
      carry.x -= step.x;
      carry.y -= step.y;
      panTo(view.x + step.x, view.y + step.y);
      place();
      raf = requestAnimationFrame(pull);
    };
    const onMove = (e) => {
      if (e.pointerId !== ev.pointerId) return;
      px = e.clientX;
      py = e.clientY;
      if (!moved && Math.hypot(px - sx, py - sy) < 3) return;
      moved = true;
      place();
      if (!raf) raf = requestAnimationFrame(pull);
    };
    const finish = (save) => {
      life.abort();
      cancelAnimationFrame(raf);
      activeDrag = null;
      dragging = false;
      d.dragging = false;
      d.pos = null;
      d.el.classList.remove('dragging');
      if (!moved || !save) { const now = placed(id); if (now) placeLayer(now, d); paintMap(); tryFocus(); return; }
      const { anchor, offset } = placeAt(pos.x, pos.y, d.size, scr);
      // Where it was dropped is where the view follows it from: no jump after the save.
      followId = id;
      followKey = JSON.stringify([anchor, offset, l.scale, scr.width, scr.height, screenScale(scr)]);
      ctx.savePlace(id, anchor, offset);
    };
    const end = (e) => { if (e.pointerId === ev.pointerId) finish(e.type === 'pointerup'); };
    activeDrag = { cancel: () => finish(false) };
    window.addEventListener('pointermove', onMove, { signal: life.signal });
    window.addEventListener('pointerup', end, { signal: life.signal });
    window.addEventListener('pointercancel', end, { signal: life.signal });
    signal.addEventListener('abort', () => { life.abort(); cancelAnimationFrame(raf); }, { once: true, signal: life.signal });
  }

  /**
   * A drag that looks elsewhere (on the backdrop or the map): `begin` runs at
   * once and gives what each move of the pointer does.
   */
  function dragView(ev, begin) {
    ev.preventDefault();
    dragging = true;
    const life = new AbortController();
    const move = begin();
    const finish = () => {
      life.abort();
      activeDrag = null;
      dragging = false;
      stage.classList.remove('panning');
      paintMap();
    };
    activeDrag = { cancel: finish };
    window.addEventListener('pointermove', (e) => { if (e.pointerId === ev.pointerId) move(e); }, { signal: life.signal });
    const end = (e) => { if (e.pointerId === ev.pointerId) finish(); };
    window.addEventListener('pointerup', end, { signal: life.signal });
    window.addEventListener('pointercancel', end, { signal: life.signal });
    signal.addEventListener('abort', () => life.abort(), { once: true, signal: life.signal });
  }
  /** Drags the view along with the pointer. */
  function panDrag(ev) {
    stage.classList.add('panning');
    dragView(ev, () => {
      const v0 = { x: view.x, y: view.y };
      return (e) => panTo(v0.x - (e.clientX - ev.clientX) / view.k, v0.y - (e.clientY - ev.clientY) / view.k);
    });
  }

  // Two fingers on a touch screen pinch to zoom around their middle and move the view with it.
  /** The view as the pinch began. */
  let pinched = { k: view.k, x: view.x, y: view.y };
  pinchable(stage, {
    signal,
    begin: () => { activeDrag?.cancel(); pinched = { k: view.k, x: view.x, y: view.y }; stage.classList.add('pinching'); },
    move: (scale, from, to) => {
      const k = clampZoom(pinched.k * scale, fit, real);
      // The screen's point under the fingers' first middle stays under their middle now.
      moveView({ k, x: pinched.x + from.x / pinched.k - to.x / k, y: pinched.y + from.y / pinched.k - to.y / k });
    },
    end: () => stage.classList.remove('pinching'),
  });

  /** Where a press on the backdrop began: a click there (not a drag) lets go of the selection. */
  let downAt = null;
  stage.addEventListener('pointerdown', (ev) => {
    downAt = null;
    if (ev.button !== 0) return;
    const target = /** @type {Element} */ (ev.target);
    if (target.closest('.osdp-map')) return;
    // Space held: the view moves, also over a layer.
    if (spaceHeld) { if (zoomed()) panDrag(ev); else ev.preventDefault(); return; }
    if (target.closest('.osdp-layer')) return;
    if (ev.pointerType !== 'touch') stage.focus({ preventScroll: true });
    downAt = { x: ev.clientX, y: ev.clientY };
    if (zoomed()) panDrag(ev);
  });
  stage.addEventListener('click', (ev) => {
    const target = /** @type {Element} */ (ev.target);
    const at = downAt;
    downAt = null;
    if (!at || target.closest('.osdp-layer, .osdp-map')) return;
    if (Math.hypot(ev.clientX - at.x, ev.clientY - at.y) < 4 && ctx.selected()) ctx.select('');
  });
  mapScreen.addEventListener('pointerdown', (ev) => {
    if (ev.button !== 0 || !zoomed()) return;
    ev.stopPropagation();
    mapScreen.focus({ preventScroll: true });
    dragView(ev, () => {
      const scr = screen();
      const box = mapScreen.getBoundingClientRect();
      const m = box.width / scr.width;
      const at = (e) => ({ x: (e.clientX - box.left) / m, y: (e.clientY - box.top) / m });
      const p = at(ev);
      const seen = seenPart(view, scr);
      // Taken by its frame, the view moves with the pointer; elsewhere it goes there first.
      const onFrame = p.x >= seen.x && p.x <= seen.x + seen.width && p.y >= seen.y && p.y <= seen.y + seen.height;
      const grab = onFrame ? { x: p.x - view.x, y: p.y - view.y } : { x: view.width / 2, y: view.height / 2 };
      if (!onFrame) panTo(p.x - grab.x, p.y - grab.y, { glide: true });
      return (e) => { const q = at(e); panTo(q.x - grab.x, q.y - grab.y); };
    });
  });
  /** The arrow keys look around a zoomed view (Shift: a whole view further); `true` when they did. */
  function lookAround(e) {
    const dir = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (!dir || !zoomed()) return false;
    e.preventDefault();
    const f = e.shiftKey ? 1 : 0.25;
    panTo(view.x + dir[0] * view.width * f, view.y + dir[1] * view.height * f, { glide: true });
    return true;
  }
  // On the map, the arrow keys look around; Home goes to the selected layer.
  mapScreen.addEventListener('keydown', (e) => {
    if (e.altKey || e.ctrlKey || e.metaKey || lookAround(e)) return;
    if (e.key === 'Home' && zoomed()) {
      e.preventDefault();
      const scr = screen();
      const r = viewAround(selectedRect(scr), view, scr, EDGE_MARGIN / view.k);
      panTo(r.x, r.y, { glide: true });
    }
  });
  // The zoom keys anywhere in the stage (a layer's arrow keys move the layer); on the backdrop the arrows look around.
  stage.addEventListener('keydown', (e) => {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    const key = e.key;
    if (key === '+' || key === '=') { e.preventDefault(); zoomStep(1); } else if (key === '-' || key === '_') { e.preventDefault(); zoomStep(-1); } else if (key === '0') { e.preventDefault(); setMode(false); } else if (key === '1') { e.preventDefault(); zoomReal(); } else if (key === 'l' || key === 'L') { e.preventDefault(); setMode(true); } else if (key === 'Escape' && e.target === stage && ctx.selected()) { e.preventDefault(); ctx.select(''); } else if (e.target === stage) lookAround(e);
  });
  // Space held over the stage (or with the focus in it) turns a drag into moving the view.
  const inStage = () => hovering || stage.contains(document.activeElement);
  const typing = (target) => target instanceof HTMLElement && (target.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName));
  window.addEventListener('keydown', (e) => {
    if (e.code !== 'Space') return;
    if (spaceHeld) { e.preventDefault(); return; }
    if (!inStage() || typing(e.target) || e.target instanceof HTMLButtonElement || e.altKey || e.ctrlKey || e.metaKey) return;
    e.preventDefault();
    spaceHeld = true;
    stage.classList.add('space-pan');
  }, { signal });
  const dropSpace = () => { spaceHeld = false; stage.classList.remove('space-pan'); };
  window.addEventListener('keyup', (e) => { if (e.code === 'Space') dropSpace(); }, { signal });
  window.addEventListener('blur', dropSpace, { signal });
  stage.addEventListener('pointerenter', () => { hovering = true; });
  stage.addEventListener('pointerleave', () => { hovering = false; });
  // The wheel and a touchpad's pinch zoom around the pointer; sideways (or with Shift) a zoomed view moves.
  stage.addEventListener('wheel', (e) => {
    const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? stage.clientHeight : 1;
    const sideways = !e.ctrlKey && (e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY));
    if (sideways) {
      if (!zoomed()) return;
      const dx = (e.deltaX || e.deltaY) * unit;
      const x = view.x;
      panTo(view.x + dx / view.k, view.y);
      if (view.x !== x) e.preventDefault();
      return;
    }
    const k = clampZoom(wheelZoom(view.k, e.deltaY * unit, e.ctrlKey), fit, real);
    const now = performance.now();
    if (Math.abs(k - view.k) > 1e-9) {
      e.preventDefault();
      wheelAt = now;
      zoomTo(k, stagePoint(e));
    } else if (e.ctrlKey || now - wheelAt < 400) e.preventDefault();
  }, { passive: false });

  /** Arrow keys move the focused layer or group a pixel (Shift: ten). */
  function nudge(e, key) {
    const dir = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (!dir || e.altKey || e.ctrlKey || e.metaKey) return;
    e.preventDefault();
    e.stopPropagation();
    const step = e.shiftKey ? 10 : 1;
    if (selectedKey() !== key) ctx.select(key, { zoom: false });
    const l = placed(key);
    if (!l) return;
    const i = Math.max(0, ANCHORS.findIndex(([k]) => k === l.anchor));
    // Offsets go inwards from a corner or edge: right or down from the start, the other way from the end.
    const sign = (side, dd) => (side === 2 ? -dd : dd);
    const off = Array.isArray(l.offset) ? [...l.offset] : [0, 0];
    off[0] += sign(i % 3, dir[0] * step);
    off[1] += sign(Math.floor(i / 3), dir[1] * step);
    const lim = ctx.data()?.limits?.offset ?? 4000;
    ctx.nudgePlace(key, off.map((v) => Math.max(-lim, Math.min(lim, v))));
  }

  return {
    el,
    /** Draws the stage's layers for the data and selection now. */
    renderStage,
    renderPreviewAs,
    refreshPictures,
    /** The user chose `key` ('' none): "Layer" zooms to it (or shows the whole screen). */
    chose(key, { zoom = true } = {}) {
      followId = '';
      if (!zoom) { focus.moved(key); return; }
      focus.chose(key);
      // Nothing selected: "Layer" shows the whole screen.
      if (!key && focus.on && zoomed()) zoomFit({ glide: true, auto: true });
    },
    /** Once the page is built: pictures, and the first zoom. */
    start() {
      built = true;
      focus.chose(selectedKey());
      paint();
      refreshPictures();
    },
    /** For the tests and the page: the focus state. */
    focus,
  };
}
