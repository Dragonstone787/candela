#!/usr/bin/env node
// Draws the website's link preview, site/static/preview.png (1200 x 630), which chats and
// search engines show for every page. GitHub's social preview takes the same file (set by
// hand under the repository's settings). Nothing of it is a photo: the flame, the name, one
// line and three of the front page's devices, drawn as the front page draws them, with
// their LEDs in one rainbow.
//
// Usage: node scripts/site-preview.mjs [FILE]   (FILE: else site/static/preview.png)
// Needs playwright-core and a Chromium headless shell, found as the browser tests find
// them (web/test/browser/harness.js).

import { readFileSync, writeFileSync } from 'node:fs';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { findChromium, findPlaywright } from '../web/test/browser/harness.js';
import { drawing, drawings } from '../site/lib.mjs';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const OUT = process.argv[2] || join(ROOT, 'site/static/preview.png');
const [W, H] = [1200, 630];
const LINE = 'Lights, fans and screens of your PC in one program';
/** The devices, in order, and their height on the picture in pixels. */
const DEVICES = [['cooler', 220], ['gpu', 140], ['keyboard', 170]];

/** A device as the front page draws it, with its LEDs lit, a hue by where they are on the picture. @param {string} name @param {number} left  where it starts, 0 to 1 @param {number} span */
function lit(name, left, span) {
  const d = drawings[name], [w] = d.size;
  const leds = d.leds.map(([x, y, lw, lh, shape]) => {
    const hue = Math.round((left + (x / w) * span) * 280), fill = `hsl(${hue} 95% 55%)`;
    return shape === 0 ? `<circle cx="${x}" cy="${y}" r="${(lw * 0.55).toFixed(2)}" fill="${fill}"/>`
      : `<rect x="${x - lw * 0.43}" y="${y - lh * 0.43}" width="${lw * 0.86}" height="${lh * 0.86}" rx="${lw * 0.1}" fill="${fill}"/>`;
  }).join('');
  // Only the drawing itself: the front page places it with styles of its own.
  const svg = /<svg[\s\S]*<\/svg>/.exec(drawing(name))?.[0];
  if (!svg) throw new Error(`site/lib.mjs: no drawing of ${name}`);
  return `<div class="dev art">${svg.replace('</svg>', `${leds}</svg>`)}</div>`;
}

// As large as asked, or smaller all together where they would be wider than the picture's middle.
const GAP = 40, ROOM = W - 2 * 72 - GAP * (DEVICES.length - 1);
const asked = DEVICES.map(([n, h]) => (drawings[n].size[0] / drawings[n].size[1]) * h);
const k = Math.min(1, ROOM / asked.reduce((a, b) => a + b, 0)), widths = asked.map((w) => w * k);
const all = widths.reduce((a, b) => a + b, 0);
let at = 0;
const devices = DEVICES.map(([n, h], i) => { const html = `<div style="flex:none;height:${(h * k).toFixed(1)}px;width:${widths[i].toFixed(1)}px">${lit(n, at / all, widths[i] / all)}</div>`; at += widths[i]; return html; }).join('');
const flame = readFileSync(join(ROOT, 'web/icon.svg'), 'utf8');

const page = `<!doctype html><html lang="en"><head><meta charset="utf-8"><link rel="stylesheet" href="/site.css"><style>
  html, body { margin: 0; width: ${W}px; height: ${H}px; overflow: hidden; background: var(--canvas); }
  .card { box-sizing: border-box; width: ${W}px; height: ${H}px; padding: 64px 72px 56px; display: flex; flex-direction: column; justify-content: space-between; }
  .name { display: flex; align-items: center; gap: 28px; }
  .name svg { width: 112px; height: 112px; }
  h1 { margin: 0; font: 600 104px/1 "Barlow Semi Condensed", sans-serif; color: var(--text); letter-spacing: -.01em; }
  p { margin: 18px 0 0; font: 500 38px/1.2 Barlow, sans-serif; color: var(--soft); }
  .row { position: absolute; left: 72px; right: 72px; bottom: 60px; display: flex; align-items: flex-end; justify-content: space-between; gap: ${GAP}px; }
  .art { width: 100%; height: 100%; }
</style></head><body><div class="card"><div><div class="name">${flame}<h1>Candela</h1></div><p>${LINE}</p></div><div class="row">${devices}</div></div></body></html>`;

const TYPES = { '.css': 'text/css', '.woff2': 'font/woff2' };
const pw = await findPlaywright();
if (!pw) throw new Error('playwright-core is missing (see docs/develop/testing.md)');
const browser = await pw.chromium.launch({ executablePath: findChromium() ?? undefined });
try {
  const tab = await browser.newPage({ viewport: { width: W, height: H } });
  await tab.route('http://preview.test/**', (r) => {
    const p = new URL(r.request().url()).pathname;
    if (p === '/') return r.fulfill({ body: page, contentType: 'text/html; charset=utf-8' });
    return r.fulfill({ body: readFileSync(join(ROOT, 'site/static', p)), contentType: TYPES[/** @type {keyof TYPES} */ (extname(p))] ?? 'application/octet-stream' });
  });
  await tab.goto('http://preview.test/');
  await tab.evaluate(() => document.fonts.ready);
  writeFileSync(OUT, await tab.screenshot({ type: 'png' }));
  console.log(`${OUT}: ${W} x ${H}`);
} finally {
  await browser.close();
}
