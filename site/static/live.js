// The front page's parts one can try: the fan curve, the display over a game, and the small screens. The values, the
// pictures and the curve's shape come from the program's own demo and its website (web/demo, web/js/lib/curve.js).
import { Readings } from './demo/demo/readings.js';
import { onScreen } from './demo/demo/overlay.js';
import { drawLayout } from './demo/demo/screens.js';
import { curveFn } from './demo/js/lib/curve.js';

const $ = (s, el = document) => el.querySelector(s), $$ = (s, el = document) => [...el.querySelectorAll(s)], clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const say = (text, values) => (window.CANDELA_WORDS?.[text] ?? text).replace(/\{(\w+)\}/g, (m, k) => values?.[k] ?? m); // as in site.js
const { fans, osd, layouts } = window.CANDELA_TRIES, still = matchMedia('(prefers-reduced-motion: reduce)'), SONG = { title: 'Night Drive', artist: 'The Test Signals' };
const readings = new Readings(Date.now() / 1000, () => fans), now = () => Date.now() / 1000;

// ── The fan curve ──
const curve = $('.curve'), plot = $('.plot svg'), rpm = $('[data-rpm]'), blades = $('.blades'), lost = $('[data-lost]');
const BOX = { x: 46, y: 14, w: 578, h: 316 }, LOW = 30, HIGH = 90, points = [[36, 24], [52, 36], [66, 62], [80, 100]];
const px = (c) => BOX.x + ((c - LOW) / (HIGH - LOW)) * BOX.w, py = (d) => BOX.y + (1 - d / 100) * BOX.h, C = (v) => Math.round(v) + ' °C';
{
  const grid = [0, 25, 50, 75, 100].map((d) => `<path class="grid" d="M${BOX.x} ${py(d)}h${BOX.w}"/><text x="${BOX.x - 9}" y="${py(d) + 5}" text-anchor="end">${d} %</text>`).join('') + [30, 45, 60, 75, 90].map((c) => `<text x="${px(c)}" y="${BOX.y + BOX.h + 25}" text-anchor="middle">${c} °C</text>`).join('');
  plot.innerHTML = `${grid}<path class="line"/><g class="here"><path/><circle r="5"/><text></text></g>${points.map((_, i) => `<g class="point" tabindex="0" role="slider" data-i="${i}"><circle class="hit" r="22"/><circle r="8"/></g>`).join('')}`;
}
const line = $('.line', plot), here = $('.here', plot), knobs = $$('.point', plot); let duty = 0, turning = 0, angle = 0, at = curveFn(points, true);
function draw() {
  at = curveFn(points, true); let d = ''; for (let c = LOW; c <= HIGH; c += .5) d += `${d ? 'L' : 'M'}${px(c).toFixed(1)} ${py(at(c)).toFixed(1)}`; line.setAttribute('d', d);
  knobs.forEach((k, i) => { const [c, v] = points[i]; k.setAttribute('transform', `translate(${px(c).toFixed(1)} ${py(v).toFixed(1)})`); k.setAttribute('aria-label', say('Point {n}', { n: i + 1 })); k.setAttribute('aria-valuemin', 0); k.setAttribute('aria-valuemax', 100); k.setAttribute('aria-valuenow', Math.round(v)); k.setAttribute('aria-valuetext', `${C(c)}, ${Math.round(v)} %`); });
}
function move(i, c, v) { points[i] = [clamp(c, i ? points[i - 1][0] + 3 : LOW, i < points.length - 1 ? points[i + 1][0] - 3 : HIGH), clamp(v, 0, 100)]; draw(); follow(); }
for (const k of knobs) {
  const i = +k.dataset.i; let held = false;
  k.addEventListener('pointerdown', (e) => { if (e.button) return; held = true; k.setPointerCapture(e.pointerId); k.focus({ preventScroll: true }); e.preventDefault(); });
  k.addEventListener('pointermove', (e) => { if (!held) return; const p = new DOMPoint(e.clientX, e.clientY).matrixTransform(plot.getScreenCTM().inverse()); move(i, LOW + ((p.x - BOX.x) / BOX.w) * (HIGH - LOW), (1 - (p.y - BOX.y) / BOX.h) * 100); });
  for (const n of ['pointerup', 'pointercancel']) k.addEventListener(n, () => { held = false; });
  k.addEventListener('keydown', (e) => { const by = { ArrowUp: [0, 2], ArrowDown: [0, -2], ArrowLeft: [-1, 0], ArrowRight: [1, 0] }[e.key]; if (!by) return; e.preventDefault(); move(i, points[i][0] + by[0], points[i][1] + by[1]); });
}
/** The line at the temperature of the moment, and the speed the fan should have there. */
function follow() {
  const c = readings.at(now())['gpu.temp'], gone = lost.checked; duty = gone ? 100 : at(c);
  $('path', here).setAttribute('d', gone ? '' : `M${px(c).toFixed(1)} ${BOX.y}V${BOX.y + BOX.h}`); const dot = $('circle', here), text = $('text', here); dot.setAttribute('cx', px(gone ? HIGH : c)); dot.setAttribute('cy', py(duty)); dot.style.visibility = gone ? 'hidden' : '';
  text.textContent = gone ? say('Sensor lost: full speed') : `${C(c)}, ${Math.round(duty)} %`; const right = !gone && c < 66; text.setAttribute('text-anchor', gone ? 'middle' : right ? 'start' : 'end'); text.setAttribute('x', gone ? BOX.x + BOX.w / 2 : px(c) + (right ? 14 : -14)); text.setAttribute('y', gone ? py(100) + 26 : clamp(py(duty) + (right ? 24 : -14), BOX.y + 18, BOX.y + BOX.h - 10));
}
lost.checked = false; lost.addEventListener('change', follow);
// A fan needs a second or two to follow. It is shown at a thirtieth of its speed: at the real one an eye sees only a grey disc.
function turn(dt) { turning += (duty * 21 - turning) * (1 - Math.exp(-dt / .7)); rpm.textContent = (Math.round(turning / 10) * 10).toLocaleString(document.documentElement.lang); if (!still.matches) { angle = (angle + (turning / 60 / 30) * 360 * dt) % 360; blades.setAttribute('transform', `rotate(${angle.toFixed(1)})`); } }

// ── The display over a game ──
const play = $('.play'), game = $('.game'), shown = $('.shown'), WHAT = { fps: ['fps', 'frame_time'], graph: ['frame_graph'], gpu: ['gpu_temp', 'gpu_load', 'gpu_power'], cpu: ['cpu_temp', 'cpu_load'], ram: ['ram_used'] };
function over() {
  const on = (v) => $(`[value="${v}"]`, play).checked, corner = $('[name=corner]:checked', play).value, [main, song] = ['metrics', 'now_playing'].map((k) => osd.settings.layers.find((l) => l.kind === k)), metrics = Object.keys(WHAT).filter(on).flatMap((k) => WHAT[k]);
  const other = corner.startsWith('top') ? corner.replace('top', 'bottom') : corner.replace('bottom', 'top');
  const layers = [{ ...main, enabled: metrics.length > 0, metrics, line: on('line'), anchor: corner }, { ...song, enabled: on('song'), anchor: other, offset: [16, 16], show: 'always' }];
  const t = now(), all = { ...osd, settings: { ...osd.settings, layers } }, values = readings.signals(t), at = (width) => onScreen(all, values, t, { song: SONG, volume: { level: .5, muted: false } }, { width, height: (width * 9) / 16 });
  // A line longer than the picture gets a bigger screen, which is then shown smaller, as a real one would be.
  let width = Math.max(560, game.clientWidth), parts = at(width); const long = Math.max(0, ...parts.map((x) => x.rect.width)) + 32; if (long > width) parts = at(width = Math.ceil(long));
  shown.style.cssText = `width:${width}px;height:${(width * 9) / 16}px;transform:scale(${game.clientWidth / width})`;
  shown.innerHTML = parts.map(({ svg, rect, opacity }) => `<div style="left:${rect.x}px;top:${rect.y}px;width:${rect.width}px;height:${rect.height}px;opacity:${opacity}">${svg}</div>`).join('');
}
play.addEventListener('change', over);

// ── The small screens ──
const shelf = $('.shelf'), START = { round: 'round_twin_rings', square: 'square_gauges', tall: 'tall_panel', wide: 'wide_strip' };
const screens = $$('[data-screen]').map((b) => { const own = layouts.filter((l) => l.suits === b.dataset.screen); return { b, own, i: own.findIndex((l) => l.id === START[b.dataset.screen]) }; });
/** Makes the picture `old` look like `next` by changing only what differs: swapping it whole would swallow a click that is under way, and costs more. */
function like(old, next) {
  if (old.nodeName !== next.nodeName || old.childNodes.length !== next.childNodes.length) { old.replaceWith(next); return; }
  if (old.nodeType === 3) { if (old.data !== next.data) old.data = next.data; return; }
  for (const { name, value } of next.attributes) if (old.getAttribute(name) !== value) old.setAttribute(name, value);
  for (const { name } of [...old.attributes]) if (!next.hasAttribute(name)) old.removeAttribute(name);
  const from = [...next.childNodes]; [...old.childNodes].forEach((x, k) => like(x, from[k]));
}
const sheet = document.createElement('template');
function paint({ b, own, i }) {
  const { layout, size: [width, height] } = own[i], t = now(), name = b.dataset.screen, source = readings.drawn(t);
  source.now = { ...source.now, 'media.title': SONG.title, 'media.artist': SONG.artist };
  // Each picture names its colours g0, g1 …: on one page they need names of their own.
  sheet.innerHTML = drawLayout(layout, { width, height, round: name === 'round' }, source, new Date(t * 1000)).replace(/( id="|url\(#)/g, `$1${name}-`);
  const next = sheet.content.firstChild; if (b.firstChild) like(b.firstChild, next); else b.append(next);
}
for (const s of screens) s.b.addEventListener('click', () => { s.i = (s.i + 1) % s.own.length; paint(s); });

// ── What is in view moves, and only that ──
// The screens get 30 pictures a second, as the real ones do; with reduced motion one, now and then.
const seen = new Set(), paintAll = () => screens.forEach(paint), DO = new Map([[curve, follow], [play, over], [shelf, () => { if (still.matches && now() - drawn > 1) { drawn = now(); paintAll(); } }]]);
let raf = 0, last = 0, drawn = 0;
const moves = () => !document.hidden && (seen.has(curve) || (seen.has(shelf) && !still.matches));
const frame = (t) => { raf = 0; if (seen.has(curve)) turn(clamp((t - last) / 1000, 0, .1)); last = t; if (seen.has(shelf) && !still.matches && now() - drawn > .03) { drawn = now(); paintAll(); } if (moves()) raf = requestAnimationFrame(frame); };
const tick = () => { if (document.hidden) return; for (const el of seen) DO.get(el)(); if (moves() && !raf) { last = performance.now(); raf = requestAnimationFrame(frame); } };
const io = new IntersectionObserver((es) => { for (const e of es) seen[e.isIntersecting ? 'add' : 'delete'](e.target); tick(); }, { rootMargin: '120px' });
paintAll(); draw(); follow(); turning = duty * 21; for (const [el, f] of DO) { f(); io.observe(el); el.dataset.ready = ''; }
setInterval(tick, 250); document.addEventListener('visibilitychange', tick); new ResizeObserver(over).observe(game);
