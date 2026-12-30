// Lighting › Effects, the first of the canvas's two modes (lighting-canvas.js):
// the linked lighting of the running profile. In the panel on the left the
// layers, right under them the devices that follow, then what happens on events; on
// the right, while something is selected, its inspector, which starts with the
// layer's effect and the way into the effect library; the library itself
// covers the stage while it is open. Its tools in the stage's toolbar: what
// shows behind the devices, Pause and slow motion, where the selected layer
// draws. Whether it is saved, undo, redo and the saved looks are in the page's
// header. One colour for everything is a row of swatches above the canvas
// only where the side nav's Quick lighting (the same swatches) isn't in view:
// on a phone and beside the rail. The master brightness is the sidebar's Now
// block's, and so is quick lighting: while a quick look covers the profile, a
// notice above says so, with the Now block's Back and Add to effects (which
// lands here, in the editor, as an edit to undo).

import { isObj } from '../lib/util.js';
import { byName, mergeList, saveMerged } from '../lib/list-change.js';
import { colourName, shownName } from '../lib/effect-words.js';
import { effect, html, nothing, render } from '../base/lit.js';
import {
  api, apiMaybe, deviceHref, h, LONG_TIMEOUT, loadDevices, loadLayout, on, reportError, requestDraw, storage, store, toast,
} from '../core.js';
import { deviceLedCount, deviceMode, findDevice, MODE_LABEL } from '../data.js';
import { cachedDrawing, deviceThumb } from '../drawings.js';
import { sceneEditor } from '../editors/layers.js';
import { effectLibrary, libraryText } from '../editors/effect-menu.js';
import { askName } from '../editors/ask-name.js';
import { addLooks, manageLooks } from './lighting-looks.js';
import { exportPack } from '../editors/pack.js';
import { now } from '../shell/now-state.js';
import { layoutOf, widthClass } from '../shell/state.js';
import { onThisPc } from '../shell.js';
import { endQuick, keepQuick, setQuickKeeper } from '../shell/quick-lighting.js';
import { ACCENT, colourLabel, ONE_COLOURS } from '../lib/quick-lighting.js';
import { ledAccent, theme, wantThemeLighting } from '../theme/appearance.js';
import { confirmDialog } from '../kit/dialog.js';
import '../kit/banner.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/menu.js';
import { inSentence, messages } from '../lib/i18n.js';

/** How long the first try to read the looks again waits, and the longest. */
const RETRY_FIRST = 2000;
const RETRY_MOST = 60_000;

/** The words it shows, in one place for translations. */
const t = messages('lighting.effects', {
  paletteKept: 'Your palette {name} is kept with the palettes.',
  devicesCount: { one: '{n} device', other: '{n} devices' },
  aLayer: 'A layer',
  layerOn: '{layer} on {where}',
  preview: 'Preview: {layers}',
  previewNone: 'Preview: no layers, so the LEDs stay dark',
  oneColour: 'One colour',
  oneColourNamed: 'One colour, {colour}',
  everythingIs: 'Everything is {colour} now.',
  everythingIsHidden: { one: 'Everything is {colour} now; {n} other layer hidden.', other: 'Everything is {colour} now; {n} other layers hidden.' },
  everythingIsAccent: 'Everything is in the accent colour now.',
  everythingIsAccentHidden: { one: 'Everything is in the accent colour now; {n} other layer hidden.', other: 'Everything is in the accent colour now; {n} other layers hidden.' },
  undo: 'Undo',
  addLayer: 'Add a layer',
  keepFailed: 'Couldn’t keep that',
  libraryUnread: 'Your looks and palettes can’t be read right now.',
  replacePalette: 'Replace your palette {name}?',
  replacePaletteText: 'You already have a palette of that name.',
  replace: 'Replace',
  'saveLook.title': 'Save as a look',
  'saveLook.label': 'Name',
  'saveLook.placeholder': 'e.g. Evening',
  'saveLook.confirm': 'Save',
  'saveLook.help': 'The layers and reactions as they are now. Looks are kept by Candela, so every browser has them.',
  lookSaved: 'Saved as the look {name}.',
  lookOn: 'The look {name} is on.',
  yourLooks: 'Your looks',
  speedFailed: 'Couldn’t change the speed',
  'follow.none': 'No devices with lighting yet. {devices} lists what Candela found.',
  'follow.devices': 'Devices',
  'follow.skip': { one: '{names} runs its own', other: '{names} run their own' },
  'follow.skipMore': '{names} and {n} more run their own',
  'follow.over': '{name} adds layers of its own',
  'follow.overMore': '{name} adds and {n} more add layers of their own',
  'follow.count': '{n} of {total} follow',
  'follow.allCount': { one: '1 device follows', other: 'All {n} devices follow' },
  'follow.withLayers': 'with layers on top',
  'follow.skips': '{mode}, skips these',
  'follow.own': 'Own',
  'follow.goneTitle': 'Not connected now; its lighting is kept in this profile',
  'follow.gone': 'not connected',
  scanFailed: 'Couldn’t look for devices',
  saveAsLook: 'Save as a look…',
  addLooks: 'Add from a file…',
  exportLooks: 'Export…',
  manageLooks: 'Looks and palettes…',
  looks: 'Looks',
  tools: 'Undo, redo and looks',
  undoTitle: 'Undo (Ctrl+Z)',
  redo: 'Redo',
  redoTitle: 'Redo (Ctrl+Y)',
  behind: 'Behind the devices',
  'bg.effect': 'Effect',
  'bg.effectTitle': 'The lighting across the whole canvas behind the devices',
  'bg.plain': 'Plain',
  'bg.plainTitle': 'Devices on a plain background',
  time: 'Time',
  play: 'Play',
  pause: 'Pause',
  pauseTitle: 'Holds every effect still, on every device, for a while; never saved',
  slow: 'Slow',
  slowTitle: 'Runs every effect at a quarter of its speed, for a while; never saved',
  showFocus: 'Show where the selected layer draws',
  'empty.stage': 'Nothing on the stage yet',
  'empty.unlinked': 'No device is linked',
  'empty.noDevices': 'No devices with lighting yet',
  'empty.place': 'Arrange them',
  'empty.add': 'Add a device',
  'empty.again': 'Look again',
  'empty.looking': 'Looking…',
  theProfile: 'the profile',
  'quick.heading': 'Quick lighting: {name} covers {profile}',
  'quick.text': 'Your layers are kept and show once you go back.',
  'quick.back': 'Back to {profile}',
  'quick.keep': 'Add to effects',
  'failed.heading': 'The lighting didn’t load',
  'failed.text': 'It loads by itself once Candela answers.',
  'failed.why': '{why}. It loads by itself once Candela answers.',
  tryAgain: 'Try again',
  oneColourGroup: 'One colour for everything',
  everythingColour: 'Everything {colour}',
  accentColour: 'Accent colour',
  everythingAccent: 'Everything in the accent colour',
  anotherColour: 'Another colour',
  devices: 'Devices',
  nowEditing: 'Now editing the {profile} profile',
  layerOfNow: '{layer} is a layer of {profile} now.',
});

/** The colours of One colour: one click lights every device in it (lib/quick-lighting.js, shared with quick lighting). */
export { ONE_COLOURS };

/** How long Pause and slow motion hold without a word from the page (the service's own limit is longer). */
const CLOCK_KEEP_MS = 60_000;

/** Fields that take typing, where Ctrl+Z is the field's own undo. */
export const typing = (/** @type {any} */ el) => el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement || el?.isContentEditable
  || (el instanceof HTMLInputElement && !['checkbox', 'radio', 'button', 'submit', 'reset', 'range', 'color', 'file'].includes(el.type));

/**
 * The places of the canvas (lighting-canvas.js) a mode draws into, and what it
 * asks of the canvas.
 * @typedef {{
 *   stage: import('./lighting-stage.js').LightingStage,
 *   signal: AbortSignal,
 *   active: () => boolean,
 *   pan: (down: PointerEvent, tap?: () => void) => void,
 *   dragging: (cancel: (() => void) | null) => void,
 *   changed: () => void,
 *   slots: { notes: HTMLElement, left: HTMLElement, bar: HTMLElement, right: HTMLElement, over: HTMLElement, tools: HTMLElement, library?: HTMLElement },
 * }} ModeHost
 */

/**
 * Effects in the canvas `host`. `reaction`: the event of a reaction to select
 * once the scene is in (a game's page links to `#/lighting/reaction/<event>`).
 * @param {ModeHost} host
 * @param {{ reaction?: string | null }} [focus]
 */
export function effectsMode(host, { reaction = null } = {}) {
  const { stage, signal, slots } = host;
  const libHost = /** @type {HTMLElement} */ (slots.library);
  const saveState = h('span', { class: 'save-state', role: 'status' });
  const st = {
    /** The error of a failed start (a banner with Try again), or null. */
    failed: /** @type {any} */ (null),
    loaded: false,
    canUndo: false,
    canRedo: false,
    /** Pause and slow motion: the engine's speed (1 normal, 0 paused); null when the service can't. */
    clock: /** @type {number | null} */ (null),
    background: storage.get('lighting.background', 'plain') === 'effect' ? 'effect' : 'plain',
    showFocus: storage.get('lighting.showFocus', false) === true,
    /** Something is selected (a layer, a reaction, a game): the inspector shows. */
    sel: /** @type {string | null} */ (null),
    /** The layer selected now, for the stage (null: something else, or nothing). */
    layer: /** @type {any} */ (null),
    /** The saved looks and own palettes (`/api/lighting/library`); null until read, or when the service can't. */
    library: /** @type {{ looks: { name: string, scene: any }[], palettes: { name: string, stops: any[] }[] } | null} */ (null),
    /** The devices with lighting, and which follow the linked layers. */
    follow: { list: /** @type {{ d: any, mode: string, over: boolean }[]} */ ([]), gone: /** @type {string[]} */ ([]) },
    hasLayout: true,
    scanning: false,
  };

  stage.modeOf = (id) => { const d = findDevice(id); return d ? (d.enabled === false ? 'off' : deviceMode(d, { devices: ownScenes() })) : null; };
  stage.setBackground(st.background);

  /** Whether a palette list or name dialog was shown while the own palettes couldn't be read. */
  let blind = false;
  const palettes = {
    palettes: () => {
      // A dialog opens: a read that failed is tried again.
      if (!st.library) { blind = true; loadLibrary(); }
      return st.library?.palettes || [];
    },
    themeColours: () => theme.value?.lighting || null,
    /** @param {string} name @param {any[]} stops */
    savePalette: async (name, stops) => {
      const unseen = blind;
      await loadLibrary();
      const lib = st.library;
      if (!lib) {
        reportError(new Error(t('libraryUnread')), t('keepFailed'));
        throw new Error(t('libraryUnread'));
      }
      // One of that name the dialog couldn't warn of (they couldn't be read) is replaced only when asked.
      if (unseen && lib.palettes.some((p) => p.name === name)
        && !await confirmDialog({ heading: t('replacePalette', { name }), message: t('replacePaletteText'), confirm: t('replace') })) return;
      blind = false;
      const next = { ...lib, palettes: [...lib.palettes.filter((p) => p.name !== name), { name, stops }] };
      await saveLibrary(next, t('paletteKept', { name }));
    },
  };

  const ed = sceneEditor({
    mode: 'linked', signal, saveState, openSelected: 'single',
    onSaved: () => { renderFollow(); paint(); },
    onHistory: ({ canUndo, canRedo }) => { st.canUndo = canUndo; st.canRedo = canRedo; stage.refreshModes(); describeStage(); paint(); },
    onSelect: (sel) => {
      const key = sel ? `${sel.type}:${sel.i}` : null;
      // Another selection: a library opened for the one before closes, changing nothing.
      if (key !== st.sel && lib) lib.done(null);
      const opened = !st.sel && key;
      st.sel = key;
      st.layer = sel?.layer || null;
      stage.setFocus(focusIds(), st.showFocus);
      paint();
      if (opened) host.changed();
    },
    onFail: (e) => { st.failed = e; paint(); },
    onLoaded: () => { st.failed = null; st.loaded = true; paint(); },
    chooseEffect: (o) => openLibrary(o),
    library: palettes,
  });

  /* ─── The effect library, over the stage ─── */

  /** The library on show: what it resolves with. @type {{ done: (c: any) => void } | null} */
  let lib = null;
  /**
   * Opens the library over the stage for the layer's effect (`current`), or to
   * add a layer (none): a promise of the choice, or null (Close, Escape, another selection).
   * @param {{ effects: any[], current?: any, tint?: (effect: any) => any, extras?: any[] }} o
   * @returns {Promise<import('../editors/effect-menu.js').EffectChoice | null>}
   */
  function openLibrary({ effects, current = null, tint = undefined, extras = [] }) {
    lib?.done(null);
    const back = /** @type {HTMLElement | null} */ (document.activeElement);
    return new Promise((resolve) => {
      const ro = new ResizeObserver(() => l.fit());
      const l = effectLibrary({
        effects, current, tint, extras, title: current ? undefined : t('addLayer'),
        onPick: (c) => done(c),
        onClose: () => done(null),
      });
      const me = { done: (/** @type {any} */ c) => done(c) };
      /** @param {any} c */
      function done(c) {
        if (lib !== me) return;
        lib = null;
        ro.disconnect();
        l.stop();
        const had = libHost.contains(document.activeElement);
        libHost.replaceChildren();
        libHost.hidden = true;
        paint();
        if (had && back?.isConnected) back.focus({ preventScroll: true });
        resolve(c);
      }
      lib = me;
      libHost.replaceChildren(l.el);
      libHost.hidden = false;
      ro.observe(l.el);
      paint();
      l.focus();
    });
  }

  /** The devices the selected layer draws on; null with no layer selected. */
  function focusIds() {
    const layer = st.layer;
    if (!layer) return null;
    const all = st.follow.list.filter((f) => f.mode === 'linked').map((f) => f.d.id);
    return new Set(Array.isArray(layer.devices) ? layer.devices.filter((id) => all.includes(id)) : all);
  }

  /** What the stage shows, for screen readers: "Preview: Rainbow wave on 2 devices; Glow on Q6 HE 8K". */
  function describeStage() {
    const layers = (ed.scene?.layers || []).filter((l) => l && l.enabled !== false);
    const on = st.follow.list.filter((f) => f.mode === 'linked');
    const where = (l) => {
      if (!Array.isArray(l.devices)) return on.length === 1 ? on[0].d.name : t('devicesCount', { n: on.length });
      const names = l.devices.map((id) => findDevice(id)?.name).filter(Boolean);
      return names.length === 1 ? names[0] : t('devicesCount', { n: names.length });
    };
    const parts = layers.slice().reverse().map((l) => t('layerOn', { layer: shownName(l.name, ed.effectInfo(l.effect?.type)) || ed.effectInfo(l.effect?.type)?.name || t('aLayer'), where: where(l) }));
    stage.describe(parts.length ? t('preview', { layers: parts.join('; ') }) : t('previewNone'));
  }

  /** The per-device effects of the scene (who skips the linked lighting). */
  const ownScenes = () => (isObj(ed.scene?.devices) ? ed.scene.devices : {});

  /* ─── One colour ─── */

  /** Lights everything in one colour (a hex, or ACCENT): the bottom layer becomes Solid, the others are hidden. */
  function oneColour(colour) {
    if (!ed.scene || !ed.effectInfo('solid')) return;
    const accent = colour === ACCENT;
    const hex = accent ? ledAccent.value || '#ffffff' : colour;
    const name = colourName(hex);
    const hidden = Math.max(0, ed.scene.layers.length - 1);
    ed.setBase({
      name: accent ? t('accentColour') : name ? t('oneColourNamed', { colour: name }) : t('oneColour'),
      enabled: true, effect: { type: 'solid', color: hex }, ...(accent && { accent }), blend: 'normal', opacity: 1, devices: null,
    });
    toast(accent ? (hidden ? t('everythingIsAccentHidden', { n: hidden }) : t('everythingIsAccent'))
      : hidden ? t('everythingIsHidden', { colour: name || hex, n: hidden }) : t('everythingIs', { colour: name || hex }), {
      timeout: 6000, action: { label: t('undo'), run: () => ed.undo() },
    });
  }

  /* ─── Saved looks (service-side, shared by every browser) ─── */

  /** The read under way, a retry waiting, and how long the next one waits. */
  let reading = /** @type {Promise<void> | null} */ (null);
  let retryTimer = 0;
  let retryIn = RETRY_FIRST;
  signal.addEventListener('abort', () => clearTimeout(retryTimer));

  /**
   * Reads the looks and palettes. A read that fails keeps what was read before and
   * is tried again, later and later (soon again after one a dialog asked for), so
   * "Looks" doesn't stay missing.
   */
  function loadLibrary(later = false) {
    if (!later) retryIn = RETRY_FIRST;
    reading ??= (async () => {
      let got = null;
      let failed = false;
      try { got = await apiMaybe('/api/lighting/library'); } catch { failed = true; }
      reading = null;
      if (signal.aborted) return;
      clearTimeout(retryTimer);
      if (failed) {
        retryTimer = window.setTimeout(() => loadLibrary(true), retryIn);
        retryIn = Math.min(retryIn * 2, RETRY_MOST);
      } else {
        retryIn = RETRY_FIRST;
        st.library = isObj(got) ? { looks: Array.isArray(got.looks) ? got.looks : [], palettes: Array.isArray(got.palettes) ? got.palettes : [] } : null;
      }
      paint();
    })();
    return reading;
  }

  /**
   * Saves the looks and palettes as `next`: read again right before, and only
   * what changed here goes in, so a look kept meanwhile on the phone stays.
   */
  async function saveLibrary(next, done) {
    const was = st.library || { looks: [], palettes: [] };
    try {
      const { next: saved } = await saveMerged({
        read: () => api.get('/api/lighting/library'),
        merge: (now) => ({
          ...now,
          looks: mergeList(was.looks, next.looks, now?.looks, byName),
          palettes: mergeList(was.palettes, next.palettes, now?.palettes, byName),
        }),
        write: (body) => api.put('/api/lighting/library', body),
      });
      st.library = saved;
      if (done) toast(done, { kind: 'ok', timeout: 2400 });
      paint();
    } catch (e) {
      reportError(e, t('keepFailed'));
      throw e;
    }
  }

  async function saveLook() {
    const scene = ed.body();
    if (!st.library) await loadLibrary();
    if (!scene || !st.library) return;
    const name = await askName({
      title: t('saveLook.title'), label: t('saveLook.label'), placeholder: t('saveLook.placeholder'), confirm: t('saveLook.confirm'),
      help: t('saveLook.help'),
      taken: st.library.looks.map((l) => l.name),
    });
    if (!name) return;
    const looks = [...st.library.looks.filter((l) => l.name !== name), { name, scene: { layers: scene.layers || [], reactions: scene.reactions || [] } }];
    await saveLibrary({ ...st.library, looks }, t('lookSaved', { name })).catch(() => {});
  }

  function applyLook(look) {
    ed.applyScene(look.scene);
    toast(t('lookOn', { name: look.name }), { timeout: 6000, action: { label: t('undo'), run: () => ed.undo() } });
  }

  /** What the looks' dialogs work on. */
  const looksOf = { library: () => st.library || { looks: [], palettes: [] }, save: saveLibrary };

  /* ─── Pause and slow motion (the engine's clock; never saved) ─── */

  let clockTimer = 0;
  async function readClock() {
    const r = await apiMaybe('/api/scene/clock').catch(() => null);
    if (signal.aborted) return;
    st.clock = isObj(r) && typeof r.speed === 'number' ? r.speed : null;
    keepClock();
    paint();
  }
  async function setClock(speed) {
    const was = st.clock;
    st.clock = speed;
    paint();
    try { await api.put('/api/scene/clock', { speed }); } catch (e) { st.clock = was; paint(); reportError(e, t('speedFailed')); }
    // The page was left while this was on its way: the lights run again, and nothing keeps them paused.
    if (signal.aborted) { clockBack(); return; }
    keepClock();
  }
  /** While paused or slowed, the page says so again now and then (the service lets go on its own otherwise). */
  function keepClock() {
    clearInterval(clockTimer);
    if (st.clock !== null && st.clock < 1) clockTimer = window.setInterval(() => api.put('/api/scene/clock', { speed: st.clock }).catch(() => {}), CLOCK_KEEP_MS);
  }
  const clockBack = () => {
    if (st.clock !== null && st.clock < 1) fetch('/api/scene/clock', { method: 'PUT', keepalive: true, headers: { 'Content-Type': 'application/json' }, body: '{"speed":1}' }).catch(() => {});
  };
  window.addEventListener('pagehide', clockBack, { signal });

  /* ─── Devices: which follow ─── */

  function renderFollow() {
    const own = ownScenes();
    const devs = (store.devices || []).filter((d) => d.enabled !== false && deviceLedCount(d));
    st.follow = {
      list: devs.map((d) => ({ d, mode: deviceMode(d, { devices: own }), over: isObj(own[d.id]) && !!own[d.id].over_linked })),
      gone: Object.keys(own).filter((id) => !(store.devices || []).some((d) => d.id === id)),
    };
    stage.refreshModes();
    stage.artDirty = true;
    stage.setFocus(focusIds(), st.showFocus);
    describeStage();
    requestDraw();
    ed.refresh();
    paint();
  }

  /** The list's small drawings, kept: the page draws again every second. @type {Map<string, { dr: unknown, el: HTMLElement }>} */
  const thumbs = new Map();
  /** @param {string} id */
  function thumbOf(id) {
    const dr = cachedDrawing(id);
    let th = thumbs.get(id);
    if (!th || th.dr !== dr) thumbs.set(id, th = { dr, el: deviceThumb(id, { cls: 'thumb-svg' }) });
    return th.el;
  }

  /** The devices that follow, in one line that opens to the list. */
  function followSummary() {
    const { list, gone } = st.follow;
    if (!list.length && !gone.length) {
      const [before, after = ''] = t('follow.none').split('{devices}');
      return html`<p class="fx-follow-none">${before}<a href="#/devices">${t('follow.devices')}</a>${after}</p>`;
    }
    const following = list.filter((f) => f.mode === 'linked').length;
    const skip = list.filter((f) => f.mode !== 'linked');
    const over = list.filter((f) => f.mode === 'linked' && f.over);
    // One line: the count, then who differs (cut short; the list below names them all).
    const names = skip.slice(0, 2).map((f) => f.d.name).join(', ');
    const line = skip.length
      ? (skip.length > 2 ? t('follow.skipMore', { names, n: skip.length - 2 }) : t('follow.skip', { names, n: skip.length }))
      : over.length ? (over.length > 1 ? t('follow.overMore', { name: over[0].d.name, n: over.length - 1 }) : t('follow.over', { name: over[0].d.name })) : '';
    const count = following < list.length ? t('follow.count', { n: following, total: list.length }) : t('follow.allCount', { n: list.length });
    return html`<details class="fx-follow" data-part="follow">
      <summary title=${line || nothing}><svg class="i" aria-hidden="true"><use href="#i-chev"></use></svg><span class="fx-follow-count">${count}</span>${line ? html`<span class="fx-follow-line">${line}</span>` : nothing}</summary>
      <ul class="fx-follow-list">
        ${list.map(({ d, mode, over: o }) => html`<li><a class=${mode === 'linked' ? 'fx-follow-row' : 'fx-follow-row skipped'} href=${deviceHref(d.id, 'lighting')}>
          ${thumbOf(d.id)}<span class="fx-follow-name">${d.name}</span>
          <span class="fx-follow-tag">${mode === 'linked' ? (o ? t('follow.withLayers') : '') : t('follow.skips', { mode: MODE_LABEL[mode] || t('follow.own') })}</span></a></li>`)}
        ${gone.map((id) => html`<li><a class="fx-follow-row skipped" href=${deviceHref(id, 'lighting')} title=${t('follow.goneTitle')}>
          <span class="thumb"></span><span class="fx-follow-name">${id}</span><span class="fx-follow-tag">${t('follow.gone')}</span></a></li>`)}
      </ul>
    </details>`;
  }

  async function rescan() {
    st.scanning = true;
    paint();
    try {
      await api.post('/api/devices/rescan', undefined, { timeout: LONG_TIMEOUT });
      await loadDevices(true);
      await loadLayout(true);
    } catch (e) { reportError(e, t('scanFailed')); }
    st.scanning = false;
    paint();
  }

  /* ─── The page ─── */

  /** In the page's header: saved or not, undo, redo, the saved looks. */
  function tools() {
    const looks = st.library?.looks || [];
    const lookItems = [
      ...(looks.length ? [{ group: t('yourLooks') }, ...looks.map((l) => ({ label: l.name, icon: 'palette', run: () => applyLook(l) }))] : []),
      ...(looks.length ? [{ separator: true }] : []),
      { label: t('saveAsLook'), icon: 'download', run: () => saveLook() },
      { label: t('addLooks'), icon: 'plus', run: () => addLooks(looksOf) },
      ...(onThisPc() ? [{ label: t('exportLooks'), icon: 'upload', run: () => exportPack({ look: true }) }] : []),
      ...(looks.length || st.library?.palettes.length ? [{ label: t('manageLooks'), icon: 'edit', run: () => manageLooks(looksOf) }] : []),
    ];
    return html`<div class="lt-tools" role="group" aria-label=${t('tools')} data-part="tools">
      ${saveState}
      <cd-button small ghost icon-only icon="undo" label=${t('undo')} title=${t('undoTitle')} data-role="undo" ?disabled=${!st.canUndo} @click=${() => ed.undo()}></cd-button>
      <cd-button small ghost icon-only icon="redo" label=${t('redo')} title=${t('redoTitle')} data-role="redo" ?disabled=${!st.canRedo} @click=${() => ed.redo()}></cd-button>
      ${st.library ? html`<cd-menu label=${t('looks')} placement="bottom-end" .items=${lookItems}>
        <cd-button small icon="palette" label=${t('looks')} data-role="looks"></cd-button></cd-menu>` : nothing}
    </div>`;
  }

  /** This mode's tools in the stage's toolbar. */
  function toolbar() {
    const paused = st.clock === 0, slow = st.clock !== null && st.clock > 0 && st.clock < 1;
    const setBg = (v) => { st.background = v; storage.set('lighting.background', v); stage.setBackground(v); paint(); };
    return html`
      <div class="lt-tool-group" role="group" aria-label=${t('behind')}>
        <cd-button small ghost label=${t('bg.effect')} title=${t('bg.effectTitle')} data-role="bg-effect" pressed=${String(st.background === 'effect')} @click=${() => setBg('effect')}></cd-button>
        <cd-button small ghost label=${t('bg.plain')} title=${t('bg.plainTitle')} data-role="bg-plain" pressed=${String(st.background === 'plain')} @click=${() => setBg('plain')}></cd-button>
      </div>
      ${st.clock === null ? nothing : html`<div class="lt-tool-group" role="group" aria-label=${t('time')}>
        <cd-button small ghost icon-only icon=${paused ? 'play' : 'pause'} label=${paused ? t('play') : t('pause')} data-role="pause" pressed=${String(paused)}
          title=${t('pauseTitle')} @click=${() => setClock(paused ? 1 : 0)}></cd-button>
        <cd-button small ghost icon-only icon="slow" label=${t('slow')} data-role="slow" pressed=${String(slow)}
          title=${t('slowTitle')} @click=${() => setClock(slow ? 1 : 0.25)}></cd-button>
      </div>`}
      <cd-button small ghost icon-only icon="target" label=${t('showFocus')} title=${t('showFocus')} data-role="focus" pressed=${String(st.showFocus)}
        ?disabled=${!st.layer} @click=${() => { st.showFocus = !st.showFocus; storage.set('lighting.showFocus', st.showFocus); stage.setFocus(focusIds(), st.showFocus); paint(); }}></cd-button>`;
  }

  function stageEmpty() {
    if (st.failed) return nothing;
    // Everything has lighting of its own: the devices are in the list on the left ("n of m follow").
    if (st.hasLayout && stage.empty()) return html`<cd-empty class="fx-stage-empty" heading=${t('empty.unlinked')}></cd-empty>`;
    // No layers: the way to the first one is in the layers' panel, and here while that panel is folded away (CSS).
    if (st.hasLayout) {
      if (!st.loaded || ed.scene?.layers?.length || lib) return nothing;
      return html`<div class="lt-invite" data-part="invite"><div>
        <p>${libraryText('emptyLinked')}</p>
        <cd-button primary small icon="plus" label=${libraryText('addFirst')} data-role="invite-add" @click=${() => ed.openAdd()}></cd-button>
      </div></div>`;
    }
    const have = (store.devices || []).some((d) => deviceLedCount(d));
    return html`<cd-empty class="fx-stage-empty" heading=${have ? t('empty.stage') : t('empty.noDevices')}
      .actions=${have
        ? html`<cd-button primary icon="layout" label=${t('empty.place')} href="#/lighting/layout"></cd-button>`
        : html`<cd-button primary icon="plus" label=${t('empty.add')} href="#/modules"></cd-button>
            <cd-button icon="refresh" label=${t('empty.again')} ?busy=${st.scanning} busy-label=${t('empty.looking')} ?disabled=${now.value.here === false} @click=${() => rescan()}></cd-button>`}></cd-empty>`;
  }

  /** Quick lighting covers this profile's layers on the devices: they don't show until it ends. */
  function quickNotice() {
    const q = now.value.quick;
    if (!q) return nothing;
    const profile = now.value.active || t('theProfile');
    return html`<cd-banner class="fx-banner fx-quick-notice" tone="info" heading=${t('quick.heading', { name: q.name, profile })}
      text=${t('quick.text')}
      .actions=${html`<cd-button small label=${t('quick.back', { profile })} data-role="quick-back" @click=${() => endQuick()}></cd-button>
        <cd-button small ghost icon="plus" label=${t('quick.keep')} data-role="quick-keep" @click=${() => keepQuick()}></cd-button>`}></cd-banner>`;
  }

  function banner() {
    if (!st.failed) return nothing;
    const e = st.failed;
    const why = String(e?.message || e || '').replace(/\.+$/, '');
    return html`<cd-banner class="fx-banner" tone="warn" heading=${t('failed.heading')}
      text=${why ? t('failed.why', { why }) : t('failed.text')}
      .actions=${html`<cd-button small label=${t('tryAgain')} data-role="retry" @click=${() => ed.retry()}></cd-button>`}></cd-banner>`;
  }

  /**
   * One colour for everything: a row above the canvas, only where the side
   * nav's Quick lighting (the same swatches) isn't beside the page.
   */
  function oneColourRow() {
    if (layoutOf(widthClass.value) === 'side') return nothing;
    return html`<div class="fx-colour" role="group" aria-label=${t('oneColourGroup')} data-part="one-colour">
      <span class="fx-colour-label" aria-hidden="true">${t('oneColour')}</span>
      ${ledAccent.value ? html`<button type="button" class="fx-swatch fx-swatch-accent" data-colour=${ledAccent.value} aria-label=${t('accentColour')} title=${t('everythingAccent')}
        ?disabled=${!st.loaded} @click=${() => oneColour(ACCENT)}><i></i></button>` : nothing}
      ${ONE_COLOURS.map((hex) => html`<button type="button" class="fx-swatch" data-colour=${hex} aria-label=${colourLabel(hex)} title=${t('everythingColour', { colour: inSentence(colourLabel(hex)) })}
        ?disabled=${!st.loaded} @click=${() => oneColour(hex)}><i></i></button>`)}
      <label class="fx-swatch fx-swatch-own" title=${t('anotherColour')}><span class="vh">${t('anotherColour')}</span>
        <input type="color" value="#ff00aa" ?disabled=${!st.loaded} @change=${(/** @type {any} */ e) => oneColour(e.target.value)}>
        <svg class="i" aria-hidden="true"><use href="#i-plus"></use></svg></label>
    </div>`;
  }

  let painting = false;
  function paint() {
    if (painting || signal.aborted) return;
    painting = true;
    try {
      render(html`${banner()}${quickNotice()}${oneColourRow()}`, slots.notes);
      // The swatches' colours (the page's security policy refuses style attributes).
      for (const sw of slots.notes.querySelectorAll('.fx-swatch[data-colour] > i')) /** @type {HTMLElement} */ (sw).style.setProperty('--sw', /** @type {HTMLElement} */ (sw.parentElement).dataset.colour || '');
      render(html`${ed.layersPanel}<section class="panel fx-devices-panel" aria-label=${t('devices')}>${followSummary()}</section>
        ${ed.reactionsPanel}`, slots.left);
      render(toolbar(), slots.bar);
      render(html`${ed.insp}`, slots.right);
      render(stageEmpty(), slots.over);
      render(tools(), slots.tools);
    } finally {
      painting = false;
    }
    host.changed();
  }

  // Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z undo and redo, outside fields that take typing.
  document.addEventListener('keydown', (e) => {
    if (!host.active() || !(e.ctrlKey || e.metaKey) || e.altKey || typing(e.target)) return;
    if (document.querySelector('dialog[open], .popover:not([hidden])')) return;
    const k = e.key.toLowerCase();
    if (k === 'z' && !e.shiftKey) { e.preventDefault(); ed.undo(); } else if (k === 'y' || (k === 'z' && e.shiftKey)) { e.preventDefault(); ed.redo(); }
  }, { signal });

  // A drag on the stage moves the view; a click on its free space selects nothing and shows every layer.
  stage.el.addEventListener('pointerdown', (e) => {
    if (!host.active() || (e.button !== 0 && e.button !== 1)) return;
    const free = !(/** @type {HTMLElement} */ (e.target).closest('.dev-box, .dev-label'));
    if (free || e.button === 1) e.preventDefault();
    host.pan(e, () => {
      if (!free || e.button !== 0) return;
      ed.showOnly(null);
      stage.setFocus(focusIds(), st.showFocus);
      ed.clearSelection();
    });
  });

  const setLayout = (l) => {
    st.hasLayout = Array.isArray(l?.devices) && l.devices.some((d) => isObj(d.placement));
    paint();
  };
  on('layout', setLayout, signal);
  if (store.layout) setLayout(store.layout);
  on('profile', () => paint(), signal);
  on('devices', () => renderFollow(), signal);
  // Back from the background or a lost connection: looks kept elsewhere meanwhile.
  on('reconnected', () => { loadLibrary(); }, signal);
  // Edits under way go into the profile they were made for; then the editor follows.
  on('profile-switched', (p) => {
    ed.followProfile().then(() => {
      if (signal.aborted) return;
      toast(t('nowEditing', { profile: p.active }), { timeout: 2400 });
      renderFollow();
    });
  }, signal);
  wantThemeLighting();
  const stopEffects = [effect(() => { now.value; theme.value; ledAccent.value; widthClass.value; paint(); })];
  paint();
  // "Add to effects" (the Now block's, or the notice's): a layer on top, here, as Add layer makes one.
  setQuickKeeper((layer) => {
    if (!st.loaded || !ed.scene || !ed.effectInfo(layer.effect?.type)) return false;
    const { type, ...settings } = layer.effect;
    if (!ed.addLayerOf(String(type), settings, { name: layer.name, accent: layer.accent })) return false;
    toast(t('layerOfNow', { layer: layer.name, profile: now.value.active || t('theProfile') }), { kind: 'ok', timeout: 6000, action: { label: t('undo'), run: () => ed.undo() } });
    return true;
  });
  /** Selects the reaction to `event` once the scene is in; the address is the page's own again. @param {string} event */
  let wanted = reaction;
  const showReaction = (event) => {
    ed.selectReaction(event);
    if (location.hash.startsWith('#/lighting/reaction/')) history.replaceState(history.state, '', '#/lighting');
  };
  ed.start({ onRestart: (ok) => { if (ok && !signal.aborted) renderFollow(); } }).then((ok) => {
    if (!ok) return;
    renderFollow();
    // Opened for one reaction: select it.
    if (wanted && !signal.aborted) showReaction(wanted);
    wanted = null;
  });
  loadDevices(true).then(() => { if (!signal.aborted) renderFollow(); }).catch(() => {});
  loadLibrary();
  readClock();

  return {
    /** Whether the inspector shows: something is selected. */
    hasRight: () => !!st.sel,
    /** Whether the library covers the stage. */
    hasLibrary: () => !!lib,
    /** The mode came on or went (the canvas's switch). @param {boolean} on */
    activate(on) {
      if (!on) lib?.done(null);
      if (on) stage.setFocus(focusIds(), st.showFocus);
    },
    /** Escape: the library closes, else the selection. Whether it did something. */
    escape() {
      if (lib) { lib.done(null); return true; }
      if (!st.sel) return false;
      ed.clearSelection();
      return true;
    },
    /** A device clicked on the stage: the layers that reach it show (null: every layer). @param {string | null} id */
    pick(id) {
      ed.showOnly(id);
      stage.setFocus(id ? new Set([id]) : focusIds(), st.showFocus);
    },
    /** Nothing selected (the inspector's Close). */
    clearSelection() { ed.clearSelection(); },
    /** Opened for a reaction (`#/lighting/reaction/<event>`). @param {string} event */
    selectReaction(event) {
      if (st.loaded) showReaction(event);
      else wanted = event;
    },
    cleanup() {
      lib?.done(null);
      setQuickKeeper(null);
      clockBack();
      clearInterval(clockTimer);
      for (const stop of stopEffects) stop();
      ed.destroy();
    },
  };
}
