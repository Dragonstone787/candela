// @ts-check
// The Lighting page: one canvas with two modes (docs/develop/website.md, "The pages").
// The stage fills the page under the header, edge to edge, its toolbar on top;
// a panel is docked on its left (the layers, or the devices), the inspector
// over its right edge while something is selected. Effects (lighting-effects.js)
// shows and edits the lighting; Arrange (lighting-layout.js) places the
// devices. Both modes are mounted at once on the one stage; switching tells
// the stage which is on and shows the other mode's panels and tools, so the
// view (zoom, pan) and the live colours stay as they are.
//
// Under ~1000 px of page the left panel folds away behind a button at the
// toolbar's start and opens over the stage; on a phone the stage is on top and
// the panels follow it.

import { h, iconBtn, storage } from '../core.js';
import { claimHeader } from '../shell/header.js';
import { LightingStage } from './lighting-stage.js';
import { effectsMode, typing } from './lighting-effects.js';
import { arrangeMode } from './lighting-layout.js';
import { messages } from '../lib/i18n.js';
import { pinchable } from '../lib/pinch.js';
import { lightingView } from '../lib/route.js';
import '../kit/segmented.js';

const t = messages('lighting.canvas', {
  mode: 'What the canvas does',
  effects: 'Effects',
  effectsTitle: 'Show and change the lighting',
  arrange: 'Arrange',
  arrangeTitle: 'Place your devices where they sit in your setup',
  toolbar: 'Canvas tools',
  'left.effects': 'Layers and reactions',
  'left.arrange': 'Devices on the layout',
  'right.effects': 'Selected layer or reaction',
  'right.arrange': 'Placement',
  zoomOut: 'Zoom out',
  zoomIn: 'Zoom in',
  fit: 'Fit',
  fitTitle: 'Show every device',
  names: 'Names',
  namesTitle: 'Show the devices’ names',
  close: 'Close',
  closeTitle: 'Close (Esc)',
  'docTitle.effects': 'Effects – Lighting – Candela',
  'docTitle.arrange': 'Arrange – Lighting – Candela',
});

/** @typedef {import('../lib/route.js').LightingMode} Mode */

/**
 * The canvas in `root`, opened at the address `rest` (after `#/lighting/`).
 * @param {HTMLElement} root
 * @param {AbortSignal} signal
 * @param {string[]} rest
 */
export function lightingCanvas(root, signal, rest = []) {
  const route = lightingView(rest);
  /** @type {Mode} */
  let mode = route.mode;
  // A click on a device in Effects shows the layers that reach it.
  const stage = new LightingStage({ onPick: (id) => { if (mode === 'effects') modes.effects.pick(id); } });

  /** One place per mode in each part of the frame; the other mode's are hidden. */
  const part = (/** @type {Mode} */ m, /** @type {string} */ cls = '') => h('div', { class: ['lt-for', cls], dataset: { for: m } });
  const slotsOf = (/** @type {Mode} */ m) => ({
    notes: part(m, 'lt-notes-of'),
    left: part(m, 'lt-left-of'),
    bar: part(m, 'lt-bar-of'),
    right: part(m, 'lt-right-of'),
    over: part(m, 'lt-over-of'),
    // In the page's header (claimHeader), not in the page.
    tools: h('div', { class: 'lt-header-tools', dataset: { for: m } }),
    library: m === 'effects' ? h('div', { class: 'lt-library', hidden: true }) : undefined,
  });
  const S = { effects: slotsOf('effects'), arrange: slotsOf('arrange') };

  /* ─── The frame ─── */

  const modeSw = /** @type {any} */ (document.createElement('cd-segmented'));
  Object.assign(modeSw, { small: true, hideLabel: true, label: t('mode') });
  modeSw.className = 'lt-mode';
  modeSw.dataset.part = 'mode';
  modeSw.options = [{ value: 'effects', label: t('effects'), title: t('effectsTitle') }, { value: 'arrange', label: t('arrange'), title: t('arrangeTitle') }];
  modeSw.value = mode;
  // The address says the mode: the page follows it (update), with the browser's Back.
  modeSw.addEventListener('change', () => { location.hash = modeSw.value === 'arrange' ? '#/lighting/layout' : '#/lighting'; });

  const panelBtn = iconBtn('layers', '', () => setLeftOpen(!frame.classList.contains('left-open')), { class: 'lt-panel-btn' });
  panelBtn.setAttribute('aria-controls', 'lt-left');
  panelBtn.setAttribute('aria-expanded', 'false');
  panelBtn.dataset.role = 'panel';

  // Names crowd a phone's stage: there they start hidden, until asked for.
  let names = storage.get('lighting.names', null) ?? !matchMedia('(max-width: 719px)').matches;
  const namesBtn = h('button', { type: 'button', class: 'btn sm ghost lt-names', 'aria-pressed': String(names), title: t('namesTitle'), dataset: { role: 'names' } }, t('names'));
  namesBtn.addEventListener('click', () => setNames(!names));
  const zoomOut = iconBtn('zoomout', t('zoomOut'), () => stage.zoomAt(1 / 1.25));
  const zoomIn = iconBtn('zoomin', t('zoomIn'), () => stage.zoomAt(1.25));
  const fitBtn = h('button', { type: 'button', class: 'btn sm ghost', title: t('fitTitle'), dataset: { role: 'fit' } }, t('fit'));
  fitBtn.addEventListener('click', () => { stage.autoFit = true; stage.fit(); });

  const bar = h('div', { class: 'lt-bar', role: 'toolbar', 'aria-label': t('toolbar'), dataset: { part: 'toolbar' } },
    panelBtn, modeSw, S.effects.bar, S.arrange.bar,
    h('div', { class: 'lt-bar-end' }, h('span', { class: 'lt-zoom', role: 'group', 'aria-label': t('fit') }, zoomOut, fitBtn, zoomIn), namesBtn));

  const closeBtn = iconBtn('x', t('close'), () => active().clearSelection(), { class: 'lt-close', title: t('closeTitle') });
  closeBtn.dataset.role = 'close-inspector';
  const right = h('aside', { class: 'lt-right', hidden: true, dataset: { part: 'inspector' } }, closeBtn, S.effects.right, S.arrange.right);
  const left = h('aside', { class: 'lt-left', id: 'lt-left', dataset: { part: 'side' } }, S.effects.left, S.arrange.left);
  const stageBox = h('div', { class: 'lt-stage', dataset: { part: 'stage' } },
    stage.el, S.effects.over, S.arrange.over, /** @type {HTMLElement} */ (S.effects.library), right);
  const frame = h('div', { class: 'lt', dataset: { mode } }, left, h('section', { class: 'lt-main' }, bar, stageBox));
  const page = h('div', { class: 'lt-page' }, h('div', { class: 'lt-notes' }, S.effects.notes, S.arrange.notes), frame);
  root.append(page);

  /* ─── Moving the view ─── */

  /** Gives up the drag under way. @type {(() => void) | null} */
  let giveUp = null;
  // Two fingers zoom and move the view, in both modes; the drag the first one began is given
  // up. Pinched as small as Fit it is Fit again, where a finger scrolls the page.
  let pinched = stage.cam;
  pinchable(stage.el, {
    signal,
    begin: () => { giveUp?.(); pinched = { ...stage.cam }; },
    move: (scale, from, to) => stage.pinchTo(pinched, scale, from, to),
    end: () => { if (stage.cam.z <= (stage.fitView()?.z ?? 0)) { stage.autoFit = true; stage.fit(); } },
  });

  /**
   * A drag from the press `down` moves the view; let go where it began, it was a `tap`.
   * At Fit there is no more to see: a finger scrolls the page there (css/pages/lighting.css).
   * @param {PointerEvent} down
   * @param {() => void} [tap]
   */
  function pan(down, tap) {
    const still = down.pointerType === 'touch' && stage.autoFit;
    const life = new AbortController();
    let last = { x: down.clientX, y: down.clientY };
    let moved = false;
    stage.el.classList.add('panning');
    const end = () => { life.abort(); giveUp = null; stage.el.classList.remove('panning'); };
    giveUp = end;
    const on = (/** @type {'pointermove' | 'pointerup' | 'pointercancel'} */ type, /** @type {(e: PointerEvent) => void} */ run) => window.addEventListener(type, (e) => { if (e.pointerId === down.pointerId) run(e); }, { signal: life.signal });
    on('pointermove', (e) => {
      if (!moved) {
        if (Math.hypot(e.clientX - last.x, e.clientY - last.y) < 4) return;
        moved = true;
        // Only now: what a press without a drag lies on still gets its click.
        stage.el.setPointerCapture(e.pointerId);
      }
      if (!still) stage.pan(e.clientX - last.x, e.clientY - last.y);
      last = { x: e.clientX, y: e.clientY };
    });
    on('pointerup', () => { end(); if (!moved) tap?.(); });
    on('pointercancel', end);
    signal.addEventListener('abort', end, { once: true, signal: life.signal });
  }

  /* ─── The modes ─── */

  /** @param {Mode} m @returns {import('./lighting-effects.js').ModeHost} */
  const hostOf = (m) => ({ stage, signal, slots: S[m], active: () => mode === m, pan, dragging: (cancel) => { giveUp = cancel; }, changed: () => { if (ready && mode === m) layout(); } });
  // The modes draw as they start, before both are there: the frame follows once they are.
  let ready = false;
  const modes = {
    effects: effectsMode(hostOf('effects'), { reaction: route.reaction }),
    arrange: arrangeMode(hostOf('arrange'), route.device),
  };
  const active = () => modes[mode];
  ready = true;

  /** How long the view takes to make room for the inspector, and how long it keeps the room after it closes. */
  const GLIDE_MS = 150;
  const KEEP_INSET_MS = 1000;
  let keepInset = 0;
  signal.addEventListener('abort', () => clearTimeout(keepInset), { once: true });

  /** Shows what the mode on has to show: its panels, its tools, the inspector while something is selected. */
  function layout() {
    for (const el of page.querySelectorAll('.lt-for')) /** @type {HTMLElement} */ (el).hidden = /** @type {HTMLElement} */ (el).dataset.for !== mode;
    const shows = active().hasRight();
    right.hidden = !shows;
    right.setAttribute('aria-label', t(`right.${mode}`));
    frame.classList.toggle('has-right', shows);
    frame.classList.toggle('has-library', active().hasLibrary());
    // Fit leaves out what the inspector covers (measured while it shows). Arrange leaves it out also while nothing is
    // picked: what is picked then doesn't go under the inspector, and the view doesn't move when it opens.
    // In Effects the view glides beside the inspector, and keeps its room for a moment after it closes, so that
    // picking another layer doesn't move it.
    const docked = getComputedStyle(right).position === 'absolute';
    const inset = !docked ? 0 : mode === 'arrange' ? parseFloat(getComputedStyle(frame).getPropertyValue('--lt-right')) || 0 : shows ? right.offsetWidth : 0;
    clearTimeout(keepInset);
    if (mode === 'effects' && inset === 0 && stage.inset.right > 0 && docked) {
      keepInset = setTimeout(() => { if (mode === 'effects' && !active().hasRight()) inset0(); }, KEEP_INSET_MS);
      return;
    }
    if (inset === stage.inset.right) return;
    stage.inset.right = inset;
    if (stage.autoFit) stage.fit(true, mode === 'effects' ? GLIDE_MS : 0);
  }

  /** The inspector stays closed: the view takes its room back. */
  function inset0() {
    stage.inset.right = 0;
    if (stage.autoFit) stage.fit(true, GLIDE_MS);
  }

  /** @param {Mode} m */
  function setMode(m) {
    if (m !== mode) {
      active().activate(false);
      mode = m;
      frame.dataset.mode = m;
      setLeftOpen(false);
      // The same stage: its camera and colours stay; its boxes change what they do.
      stage.setMode(m);
      active().activate(true);
    }
    modeSw.value = m;
    left.setAttribute('aria-label', t(`left.${m}`));
    panelBtn.setAttribute('aria-label', t(`left.${m}`));
    panelBtn.title = t(`left.${m}`);
    document.title = t(m === 'arrange' ? 'docTitle.arrange' : 'docTitle.effects');
    claimHeader(page, { actions: S[m].tools });
    layout();
  }

  /** @param {boolean} on */
  function setNames(on) {
    names = on;
    storage.set('lighting.names', on);
    namesBtn.setAttribute('aria-pressed', String(on));
    stage.names = on;
    stage.setNames(on);
    stage.renderOverlay();
    stage.changed();
    if (mode === 'arrange') modes.arrange.activate(true);
  }

  /** Whether the left panel is folded away (a narrow page): it opens over the stage. */
  const folded = () => getComputedStyle(panelBtn).display !== 'none';
  /** @param {boolean} open */
  function setLeftOpen(open) {
    frame.classList.toggle('left-open', open);
    panelBtn.setAttribute('aria-expanded', String(open));
    if (open) /** @type {HTMLElement | null} */ (left.querySelector('button, [href], input'))?.focus({ preventScroll: true });
  }
  // Opened over the stage, the panel closes once something in it is picked or the stage is touched.
  left.addEventListener('click', (e) => {
    if (frame.classList.contains('left-open') && folded() && /** @type {HTMLElement} */ (e.target).closest('.item, .tree-item, a[href]')) setLeftOpen(false);
  });
  stageBox.addEventListener('pointerdown', () => { if (frame.classList.contains('left-open')) setLeftOpen(false); }, { capture: true });

  // The wheel pans, Ctrl + wheel zooms, in both modes.
  stage.el.addEventListener('wheel', (e) => {
    e.preventDefault();
    const r = stage.el.getBoundingClientRect();
    if (e.ctrlKey || e.metaKey) stage.zoomAt(Math.exp(-e.deltaY * 0.0022), e.clientX - r.left, e.clientY - r.top);
    else stage.pan(-(e.shiftKey ? e.deltaY : e.deltaX), -(e.shiftKey ? 0 : e.deltaY));
  }, { passive: false });

  // Escape: the panel opened over the stage closes, else the library, else the selection.
  document.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey) return;
    if (document.querySelector('dialog[open], .popover:not([hidden]), :popover-open')) return;
    if (typing(e.target) && !/** @type {HTMLElement} */ (e.target).closest('.lt-library')) return;
    if (frame.classList.contains('left-open')) { setLeftOpen(false); panelBtn.focus(); e.preventDefault(); return; }
    if (active().escape()) e.preventDefault();
  }, { signal });

  // Where the frame starts, so the stage reaches the window's bottom (css/pages/lighting.css);
  // and the inspector's width, which changes with the window, so Fit keeps leaving it out.
  const measure = () => page.style.setProperty('--lt-top', `${Math.round(frame.getBoundingClientRect().top + window.scrollY)}px`);
  const ro = new ResizeObserver(() => { measure(); layout(); });
  ro.observe(page);
  ro.observe(right);
  window.addEventListener('resize', measure, { signal });

  // The stage starts with the rest of the page: it fits once it has its size.
  stage.setNames(names);
  stage.names = names;
  stage.setMode(mode);
  setMode(mode);

  return {
    /** The same page at another address: the other mode, or something to select in it. @param {string[]} r */
    update(r) {
      const next = lightingView(r);
      setMode(next.mode);
      if (next.device) modes.arrange.focus(next.device);
      if (next.reaction) modes.effects.selectReaction(next.reaction);
    },
    cleanup() {
      ro.disconnect();
      modes.effects.cleanup();
      modes.arrange.cleanup();
      stage.destroy();
    },
  };
}
