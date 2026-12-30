// The on-screen display page's preview: where layers sit with display scaling,
// its zoom (fit, real size, the stops, the wheel, around the pointer, kept per
// screen), a zoomed view of a layer, and the map.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  anchorFor, clampView, clampZoom, edgePull, fitZoom, inView, layerPosition, layerRect, mapCorner, mapScale, placeAt,
  placeView, realZoom, restoredView, savedView, screenScale, seenPart, stepZoom, toScreen, toView, viewAround,
  viewCentredOn, viewShowing, wheelZoom, ZOOM_MAX, zoomAround, zoomedIn, zoomText,
} from '../js/lib/osd.js';

const ULTRAWIDE = { width: 5120, height: 1440, scale: 1 };
const close = (a, b, msg) => assert.ok(Math.abs(a - b) < 1e-9, `${msg ?? ''} ${a} ≠ ${b}`);

test('layers sit where the overlay puts them, display scaling included', () => {
  const size = { width: 200, height: 100 };
  // At 100 % (or a monitor that doesn't say) it is layerPosition with the size.
  assert.deepEqual(layerRect({ anchor: 'top_left', offset: [16, 16] }, size, { width: 1920, height: 1080 }), { x: 16, y: 16, width: 200, height: 100 });
  assert.deepEqual(layerRect({ anchor: 'bottom', offset: [0, 96] }, { width: 220, height: 96 }, ULTRAWIDE), { x: 2450, y: 1248, width: 220, height: 96 });
  // A 4K monitor at 150 %: the overlay draws the layer and its offset half as large again.
  assert.deepEqual(layerRect({ anchor: 'top_right', offset: [16, 16] }, size, { width: 3840, height: 2160, scale: 1.5 }), { x: 3516, y: 24, width: 300, height: 150 });
  assert.deepEqual(layerRect({}, size, { width: 1920, height: 1080 }), { x: 0, y: 0, width: 200, height: 100 }, 'no anchor or offset: the top left');
  assert.equal(screenScale({ width: 1, height: 1, scale: 1.25 }), 1.25);
  assert.equal(screenScale({ width: 1, height: 1, scale: 0 }), 1);
  assert.equal(screenScale({ width: 1, height: 1, scale: NaN }), 1);
});

test('a dropped layer keeps its place, display scaling included', () => {
  const size = { width: 156, height: 104 };
  for (const screen of [ULTRAWIDE, { width: 2560, height: 1440, scale: 1.25 }, { width: 3840, height: 2160, scale: 1.5 }]) {
    const { width: w, height: hh } = screen;
    for (const [x, y] of [[16, 16], [Math.round(w / 2) - 50, 30], [w - 400, hh - 300], [40, Math.round(hh / 2)]]) {
      const { anchor, offset } = placeAt(x, y, size, screen);
      const r = layerRect({ anchor, offset }, size, screen);
      assert.ok(Math.abs(r.x - x) <= 1 && Math.abs(r.y - y) <= 1, `${screen.width} × ${screen.height} at ${x},${y}: ${r.x},${r.y}`);
    }
  }
  // At 100 % it is exactly anchorFor.
  assert.deepEqual(placeAt(4948, 16, size, ULTRAWIDE), anchorFor(4948, 16, size, ULTRAWIDE));
  assert.deepEqual(placeAt(4948, 16, size, ULTRAWIDE), { anchor: 'top_right', offset: [16, 16] });
  // At 150 % the offset is stored at 100 %.
  assert.deepEqual(placeAt(3516, 24, { width: 200, height: 100 }, { width: 3840, height: 2160, scale: 1.5 }), { anchor: 'top_right', offset: [16, 16] });
  assert.deepEqual(layerPosition('top_right', [16, 16], size, ULTRAWIDE), { x: 4948, y: 16 });
});

test('the zoom goes from the whole screen to four times real size', () => {
  const stage = { width: 1070, height: 301 };
  const fit = fitZoom(stage, ULTRAWIDE);
  close(fit, 1070 / 5120, 'the ultrawide fits by its width');
  close(fitZoom({ width: 1070, height: 400 }, { width: 1080, height: 1920 }), 400 / 1920, 'a portrait screen by its height');
  assert.equal(fitZoom(stage, { width: 0, height: 0 }), 0, 'no screen');
  assert.equal(realZoom(1), 1);
  close(realZoom(1.5), 1 / 1.5, 'on a 150 % screen a CSS pixel is one and a half of its pixels');
  assert.equal(realZoom(0), 1);
  const real = realZoom(1);
  assert.equal(clampZoom(0.01, fit, real), fit, 'never smaller than the whole screen');
  assert.equal(clampZoom(10, fit, real), ZOOM_MAX * real, 'never more than four times real size');
  assert.equal(clampZoom(NaN, fit, real), fit);
  assert.equal(clampZoom(1, 6, real), 6, 'a tiny screen: fit is all there is');
  assert.ok(zoomedIn(fit * 1.1, fit) && !zoomedIn(fit, fit) && !zoomedIn(fit * 1.001, fit));
  assert.equal(zoomText(fit, real), '21 %');
  assert.equal(zoomText(1 / 1.5, realZoom(1.5)), '100 %');
});

test('the buttons step through fit, the stops of real size and the most', () => {
  const fit = 1070 / 5120;
  const real = 1;
  const ins = [];
  for (let k = fit; ins.length < 20;) {
    const next = stepZoom(k, 1, fit, real);
    if (next === k) break;
    ins.push(Math.round(next * 1000) / 1000);
    k = next;
  }
  assert.deepEqual(ins, [0.25, 0.333, 0.5, 0.667, 1, 1.5, 2, 3, 4]);
  assert.equal(stepZoom(4, 1, fit, real), 4, 'at the most it stays');
  assert.equal(stepZoom(1, -1, fit, real), 2 / 3);
  assert.equal(stepZoom(0.3, -1, fit, real), 0.25);
  assert.equal(stepZoom(0.24, -1, fit, real), fit, 'below the lowest stop: the whole screen');
  assert.equal(stepZoom(fit, -1, fit, real), fit);
  // On a 150 % screen the stops are of its real size.
  close(stepZoom(0.6, 1, 0.2, realZoom(1.5)), 1 / 1.5);
});

test('the wheel zooms in steps and a pinch more finely', () => {
  close(wheelZoom(1, -100), Math.exp(0.15), 'a notch up zooms in');
  close(wheelZoom(1, 100) * wheelZoom(1, -100), 1, 'up and down again: back where it was');
  assert.ok(wheelZoom(1, -10, true) > wheelZoom(1, -10), 'a pinch’s small steps count more');
});

test('zooming keeps the point under the pointer where it is', () => {
  const stage = { width: 1000, height: 500 };
  const screen = { width: 3440, height: 1440 };
  const fit = fitZoom(stage, screen);
  const atFit = placeView({ k: fit, x: 0, y: 0 }, stage, screen, 12);
  // The whole screen: centred along the axis with room to spare.
  close(atFit.x, 0);
  close(atFit.y, -(500 / fit - 1440) / 2);
  const at = { x: 750, y: 120 };
  const under = toScreen(at, atFit, fit);
  for (const k of [0.5, 1, 2.7, 4]) {
    const v = zoomAround(atFit, k, at, stage, screen, 12);
    const now = toScreen(at, v, k);
    close(now.x, under.x, `x at ${k}`);
    close(now.y, under.y, `y at ${k}`);
  }
  // Out again, back to the whole screen, centred whatever the pointer.
  const back = zoomAround(zoomAround(atFit, 2, at, stage, screen, 12), fit, { x: 10, y: 10 }, stage, screen, 12);
  close(back.x, atFit.x);
  close(back.y, atFit.y);
  // Near an edge it stops 12 CSS pixels past it.
  assert.deepEqual(placeView({ k: 1, x: 5000, y: 5000 }, stage, screen, 12), { k: 1, x: 3440 - 1000 + 12, y: 1440 - 500 + 12 });
  assert.deepEqual(placeView({ k: 2, x: -500, y: -500 }, stage, screen, 12), { k: 2, x: -6, y: -6 });
  const centred = viewCentredOn(1, { x: 100, y: 100 }, stage, screen, 12);
  assert.deepEqual(centred, { k: 1, x: -12, y: -12 }, 'centred on a point near the top left: kept on the screen');
});

test('the zoom and where it looks are kept per screen', () => {
  const stage = { width: 1000, height: 400 };
  const screen = { width: 3440, height: 1440 };
  const fit = fitZoom(stage, screen);
  assert.deepEqual(savedView({ k: fit, x: 0, y: 0 }, true, stage, screen, 1), { fit: true });
  const v = { k: 1.5, x: 1000, y: 500 };
  const saved = savedView(v, false, stage, screen, 1);
  assert.deepEqual(saved, { zoom: 1.5, cx: 0.3876, cy: 0.4398 });
  const back = restoredView(saved, fit, stage, screen, 1, 12);
  assert.ok(back && back.k === 1.5 && Math.abs(back.x - 1000) < 1 && Math.abs(back.y - 500) < 1, JSON.stringify(back));
  // Kept as a share of real size: on a 150 % screen it is the same share.
  const hidpi = restoredView(saved, fit, stage, screen, realZoom(1.5), 12);
  close(/** @type {any} */ (hidpi).k, 1.5 / 1.5);
  // Fit, nothing, rubbish or a zoom below fit: the whole screen.
  for (const x of [{ fit: true }, null, 'close', { zoom: -1, cx: 0, cy: 0 }, { zoom: 2 }, { zoom: 0.01, cx: 0.5, cy: 0.5 }]) {
    assert.equal(restoredView(x, fit, stage, screen, 1, 12), null, JSON.stringify(x));
  }
});

test('a zoomed view stays on the screen and shows the edge a layer keeps its distance from', () => {
  const view = { width: 1070, height: 420 };
  // The ultrawide's Performance layer, top right, 16 px in.
  const perf = layerRect({ anchor: 'top_right', offset: [16, 16] }, { width: 220, height: 96 }, ULTRAWIDE);
  assert.deepEqual(perf, { x: 4884, y: 16, width: 220, height: 96 });
  const v = viewAround(perf, view, ULTRAWIDE, 12);
  assert.deepEqual(v, { x: 4062, y: -12, width: 1070, height: 420 }, '12 px past the top and right edges');
  assert.ok(inView(perf, v));
  // In the view: 28 px from its right edge (16 on the screen, 12 past it).
  const at = toView(perf, v, 1);
  assert.deepEqual(at, { x: 822, y: 28 });
  assert.equal(view.width - (at.x + perf.width), 28);
  // A layer in the middle is centred.
  const mid = layerRect({ anchor: 'center', offset: [0, 0] }, { width: 220, height: 96 }, ULTRAWIDE);
  const vm = viewAround(mid, view, ULTRAWIDE, 12);
  assert.equal(vm.x + vm.width / 2, mid.x + mid.width / 2);
  assert.equal(vm.y + vm.height / 2, mid.y + mid.height / 2);
  // Kept on the screen, in whole pixels.
  assert.deepEqual(clampView({ x: -500, y: 5000, width: 1070, height: 420 }, ULTRAWIDE), { x: 0, y: 1020, width: 1070, height: 420 });
  assert.deepEqual(clampView({ x: 10.6, y: 20.2, width: 1070, height: 420 }, ULTRAWIDE), { x: 11, y: 20, width: 1070, height: 420 });
  // A screen narrower than the view is centred in it.
  assert.deepEqual(clampView({ x: 300, y: 0, width: 2200, height: 420 }, { width: 1920, height: 1080 }, 12), { x: -140, y: 0, width: 2200, height: 420 });
});

test('the view follows a layer only as far as it must', () => {
  const screen = { width: 3440, height: 1440 };
  const view = { x: 0, y: 0, width: 1000, height: 400 };
  assert.deepEqual(viewShowing(view, { x: 1100, y: 100, width: 200, height: 50 }, screen, 16), { x: 316, y: 0, width: 1000, height: 400 }, 'off to the right');
  assert.deepEqual(viewShowing({ ...view, x: 300 }, { x: 100, y: 100, width: 200, height: 50 }, screen, 16), { x: 84, y: 0, width: 1000, height: 400 }, 'off to the left');
  assert.deepEqual(viewShowing(view, { x: 100, y: 500, width: 200, height: 50 }, screen, 16), { x: 0, y: 166, width: 1000, height: 400 }, 'below');
  assert.deepEqual(viewShowing(view, { x: 100, y: 100, width: 200, height: 50 }, screen, 16), view, 'already shown: it stays');
  assert.deepEqual(viewShowing(view, { x: 500, y: 0, width: 2000, height: 50 }, screen, 16).x, 484, 'wider than the view: its start');
  assert.deepEqual(viewShowing(view, { x: 3400, y: 10, width: 40, height: 20 }, screen, 16, 12).x, 2452, 'kept on the screen');
  assert.ok(!inView({ x: 990, y: 10, width: 20, height: 20 }, view));
});

test('points move between the screen and a zoomed view', () => {
  const view = { x: 4062, y: -12 };
  const k = 1 / 1.5;
  for (const p of [{ x: 4884, y: 16 }, { x: 0, y: 0 }, { x: 5120, y: 1440 }]) {
    const back = toScreen(toView(p, view, k), view, k);
    close(back.x, p.x);
    close(back.y, p.y);
  }
  assert.deepEqual(toView({ x: 4884, y: 16 }, view, 0.5), { x: 411, y: 14 });
  assert.deepEqual(toScreen({ x: 0, y: 0 }, view, 0.5), view, 'the view’s corner');
});

test('the map holds the whole screen in its box', () => {
  const box = { width: 200, height: 110 };
  for (const [w, hh] of [[5120, 1440], [3440, 1440], [2560, 1440], [3840, 2160], [1920, 1080]]) {
    const m = mapScale({ width: w, height: hh }, box);
    assert.ok(w * m <= box.width + 1e-9 && hh * m <= box.height + 1e-9, `${w} × ${hh} fits`);
    assert.ok(Math.abs(w * m - box.width) < 1e-9 || Math.abs(hh * m - box.height) < 1e-9, `${w} × ${hh} fills one side`);
  }
  close(mapScale(ULTRAWIDE, box) * 1440, 56.25, 'the ultrawide is a strip');
  assert.equal(mapScale({ width: 0, height: 0 }, box), 0);
  // Its frame: the part of the screen the view shows.
  assert.deepEqual(seenPart({ x: 4062, y: -12, width: 1070, height: 420 }, ULTRAWIDE), { x: 4062, y: 0, width: 1058, height: 408 });
  assert.deepEqual(seenPart({ x: -140, y: 0, width: 2200, height: 420 }, { width: 1920, height: 1080 }), { x: 0, y: 0, width: 1920, height: 420 });
});

test('the map goes in the corner that hides least of the layers', () => {
  const view = { width: 1070, height: 420 };
  const map = { width: 220, height: 84 };
  const box = (x, y) => ({ x, y, width: 220, height: 96 });
  assert.equal(mapCorner(view, map, box(822, 28)), 'bottom_left', 'a layer top right');
  assert.equal(mapCorner(view, map, box(28, 296)), 'top_right', 'a layer bottom left');
  assert.equal(mapCorner(view, map, box(822, 296)), 'top_left', 'a layer bottom right');
  // In the middle every corner is as far: the first, unless it hides another layer.
  assert.equal(mapCorner(view, map, box(425, 162)), 'bottom_left');
  assert.equal(mapCorner(view, map, box(425, 162), [box(10, 320)]), 'bottom_right');
  // A layer as wide as the view along the bottom: a top corner.
  assert.ok(mapCorner(view, map, { x: 0, y: 330, width: 1070, height: 90 }).startsWith('top'));
  assert.equal(mapCorner(view, map, null), 'bottom_left', 'no layer');
});

test('dragging towards an edge pulls a zoomed view along', () => {
  assert.equal(edgePull(500, 1000, 40), 0);
  assert.equal(edgePull(40, 1000, 40), 0);
  close(edgePull(5, 1000, 40), -35 / 40);
  assert.equal(edgePull(1000, 1000, 40), 1);
  assert.equal(edgePull(1100, 1000, 40), 1.5, 'past the edge, at most one and a half');
  assert.equal(edgePull(-50, 1000, 40), -1.5);
  assert.equal(edgePull(5, 1000, 0), 0, 'no zone');
});
