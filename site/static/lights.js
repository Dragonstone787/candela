// The lights of the front page. They are drawn by the program's own effects, as its demo has them (web/demo/lights.js,
// the same settings and the same look as crates/candela-core/src/effects.rs): here are only the places of the LEDs,
// and the picker. An effect runs once across everything that stands together.
import { Lights } from './demo/demo/lights.js';

const say = (text) => window.CANDELA_WORDS?.[text] ?? text; // as in site.js
const $ = (s, el = document) => el.querySelector(s), $$ = (s, el = document) => [...el.querySelectorAll(s)], clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const D = window.CANDELA_DRAWINGS, FX = window.CANDELA_EFFECTS, still = matchMedia('(prefers-reduced-motion: reduce)');
const desk = $('.desk'), stage = $('.stage'), HIT = [{ type: 'flash', color: '#ff1420', duration_ms: 450 }, { type: 'ripple', color: '#ff1420', duration_ms: 1100, width: 0.22, origin: [0.5, 0.4] }].map((effect) => ({ event: 'hit', effect }));
const S = { kind: 'rainbow_wave', paused: false, born: performance.now() };

// ── Where the LEDs are: one canvas for the desk, one for the parts below it ──
const layoutOf = (counts) => { let n = 0; const devices = counts.map((c, i) => { const d = { id: 'd' + i, led_start: n, zones: [{ led_count: c }] }; n += c; return d; }); return { devices, leds: Array.from({ length: n }, () => [0, 0]) }; };
const groups = ['.stage', '.parts'].map((sel) => {
  let from = 0; const devs = $$(sel + ' .dev').map((el) => { const zones = el.dataset.zones?.split(' ').map(Number), cv = document.createElement('canvas'); el.append(cv); const leds = D[el.dataset.dev].leds.filter((l) => !zones || zones.includes(l[5])), d = { el, cv, g: cv.getContext('2d'), view: el.dataset.view.split(' ').map(Number), leds, from, seen: false }; from += leds.length; return d; });
  return { devs, lights: new Lights(layoutOf(devs.map((d) => d.leds.length)), []) };
});
const devs = groups.flatMap((g) => g.devs);
function place() {
  const dpr = Math.min(2, devicePixelRatio || 1);
  for (const { devs, lights } of groups) {
    const r = devs.map((d) => d.el.getBoundingClientRect()), l = Math.min(...r.map((x) => x.left)), t = Math.min(...r.map((x) => x.top)), w = Math.max(...r.map((x) => x.right)) - l, h = Math.max(...r.map((x) => x.bottom)) - t;
    devs.forEach((d, i) => { const s = r[i].width / d.view[2], cw = Math.round(r[i].width * dpr), ch = Math.round(r[i].height * dpr); d.k = s * dpr; if (d.cv.width !== cw || d.cv.height !== ch) { d.cv.width = cw; d.cv.height = ch; }
      d.leds.forEach(([x, y], n) => { const p = lights.points[d.from + n]; p.x = (r[i].left - l + (x - d.view[0]) * s) / w; p.y = (r[i].top - t + (y - d.view[1]) * s) / h; }); });
  }
}

// ── Painting ──
let off = '';
function paint(d, rgb, points, on) {
  const { g, k, view: [vx, vy] } = d; g.clearRect(0, 0, d.cv.width, d.cv.height);
  d.leds.forEach(([x, y, w, h, shape], n) => {
    const i = d.from + n, lit = on === null ? 1 : clamp(on / 450 - Math.hypot(points[i].x - 0.5, points[i].y - 0.4) * 2, 0, 1); // they come on once, from the middle outwards
    if (lit < 1) { g.fillStyle = off; dot(g, (x - vx) * k, (y - vy) * k, w * k, h * k, shape); if (!lit) return; g.globalAlpha = lit; }
    g.fillStyle = `rgb(${rgb[i * 3]},${rgb[i * 3 + 1]},${rgb[i * 3 + 2]})`; dot(g, (x - vx) * k, (y - vy) * k, w * k, h * k, shape); g.globalAlpha = 1;
  });
}
function dot(g, x, y, w, h, shape) { if (shape === 0) { g.beginPath(); g.arc(x, y, w * .55, 0, 7); g.fill(); } else if (shape === 2) { g.beginPath(); g.roundRect(x - w * .43, y - h * .43, w * .86, h * .86, w * .1); g.fill(); } else g.fillRect(x - w / 2, y - h / 2, w, h); }
const chips = $$('[data-effect]').map((b) => { const lights = new Lights(layoutOf([14]), []); lights.points.forEach((p, i) => { p.x = (i + .5) / 14; p.y = .85; }); return { b, kind: b.dataset.effect, g: $('canvas', b).getContext('2d'), lights }; });
const lcds = $$('.d-lcd'); let shown = '';
const starting = (now) => !still.matches && now - S.born < 1500;
// The temperature on the cooler goes up and down as a graphics card's does; the gauge follows it.
const warmth = () => 60 + 16 * Math.sin(groups[0].lights.time * .35 - 1);
function paintAll(dt, now) {
  off = getComputedStyle(document.body).getPropertyValue('--led-off'); const on = starting(now) ? now - S.born : null, signals = { 'gpu.temp': warmth() };
  for (const { devs, lights } of groups) { lights.step(dt, signals); if (!devs.some((d) => d.seen)) continue; const rgb = lights.frame(); for (const d of devs) if (d.seen) paint(d, rgb, lights.points, on); }
  if (groups[0].devs.some((d) => d.seen)) for (const { g, lights } of chips) { lights.step(dt, signals); const rgb = lights.frame(); for (let i = 0; i < 14; i++) { g.fillStyle = `rgb(${rgb[i * 3]},${rgb[i * 3 + 1]},${rgb[i * 3 + 2]})`; g.fillRect(i * 8, 0, 6, 8); } }
  const t = Math.round(warmth()) + '°'; if (t !== shown) { shown = t; for (const l of lcds) l.textContent = t; }
}
let raf = 0, last = 0, due = true;
const frame = (now) => { raf = 0; if (due || now - last > 30) { const dt = S.paused || still.matches ? 0 : clamp((now - last) / 1000, 0, .1); last = now; due = false; paintAll(dt, now); } if (!S.paused && !still.matches && !document.hidden && devs.some((d) => d.seen)) raf = requestAnimationFrame(frame); };
const wake = () => { due = true; if (!raf) { last = performance.now(); raf = requestAnimationFrame(frame); } };

// ── The effect, as the program would store it ──
function apply() { for (const g of groups) g.lights.setScene({ layers: [{ name: 'desk', effect: FX[S.kind] }], reactions: HIT }); for (const c of chips) c.lights.setScene({ layers: [{ name: 'chip', effect: FX[c.kind] }] }); wake(); }

function choose(kind) { S.kind = kind; for (const c of chips) c.b.setAttribute('aria-pressed', c.kind === kind); apply(); }
for (const c of chips) c.b.addEventListener('click', () => choose(c.kind));
const pause = $('[data-pause]'), toggle = () => { S.paused = !S.paused; pause.setAttribute('aria-label', S.paused ? say('Play the lights') : say('Pause the lights')); pause.classList.toggle('paused', S.paused); wake(); };
pause.addEventListener('click', toggle); pause.toggleAttribute('data-off', still.matches);
$('[data-hit]').addEventListener('click', () => { if (S.paused) toggle(); for (const g of groups) g.lights.event('hit'); wake(); });

const all = () => { place(); wake(); };
new ResizeObserver(all).observe(document.body); addEventListener('load', all); document.addEventListener('visibilitychange', wake); new MutationObserver(wake).observe(document.documentElement, { attributeFilter: ['data-theme'] });
const io = new IntersectionObserver((es) => { for (const e of es) devs.find((d) => d.el === e.target).seen = e.isIntersecting; wake(); }, { rootMargin: '80px' }); devs.forEach((d) => io.observe(d.el));
place(); choose(S.kind); desk.dataset.ready = ''; window.candelaLights = { S, groups };
