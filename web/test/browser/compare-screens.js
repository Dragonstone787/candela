// The screen designer's drawing beside the service's own picture of the same
// layout, for every layout Candela ships, in the website's light and dark
// theme: how many pixels differ, and a picture of the two side by side for each.
// It needs a running Candela (the demo is enough), so it is no test of its own.
//
//   node test/browser/compare-screens.js --port=7877 [--out=<folder>] [--only=round_clock,…]
//
// Both draw with the same values: the service's now, and for what the PC hasn't
// the service's examples (60 % of a gauge's scale, 42 otherwise), and the same
// minute. A pixel differs when a colour channel is more than 48 apart; text that
// moves by a pixel already counts, so a few percent is the edge of letters.

import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { findChromium, findPlaywright } from './harness.js';

const arg = (name, fallback) => process.argv.find((a) => a.startsWith(`--${name}=`))?.split('=')[1] ?? fallback;
const port = arg('port', '7877');
const out = arg('out', '');
const only = arg('only', '').split(',').filter(Boolean);
const base = `http://127.0.0.1:${port}`;

const { chromium } = /** @type {any} */ (await findPlaywright());
const browser = await chromium.launch({ executablePath: findChromium() });
const results = [];
for (const scheme of ['dark', 'light']) {
  const page = await browser.newPage({ viewport: { width: 1400, height: 900 }, colorScheme: scheme });
  await page.goto(`${base}/#/home`);
  await page.waitForFunction(() => !!document.querySelector('#main'), null, { timeout: 15000 });
  const presets = (await (await fetch(`${base}/api/lcd/presets`)).json()).presets.filter((/** @type {any} */ p) => !only.length || only.includes(p.id));
  for (const preset of presets) {
    const [w, h] = preset.sizes?.[0] || [480, 480];
    const k = Math.min(1, 480 / Math.max(w, h));
    const [sw, sh] = [Math.max(16, Math.round(w * k)), Math.max(16, Math.round(h * k))];
    const res = await fetch(`${base}/api/lcd/layout/picture`, { method: 'POST', headers: { 'content-type': 'application/json', origin: base }, body: JSON.stringify({ layout: preset.layout, suits: preset.suits, size: [w, h] }) });
    const jpeg = Buffer.from(await res.arrayBuffer());
    const diff = await page.evaluate(async ({ layout, sw, sh, jpeg, round }) => {
      const { lcdDesigner } = await import('/js/editors/lcd-designer.js');
      const signals = (await (await fetch('/api/signals')).json()).signals || {};
      // What the service fills in for the values this PC hasn't.
      // A gauge's, bar's or dots' value sits at 60 % of its scale (the last one
      // wins, as in the service), anything else is 42; songs show nothing.
      const values = { ...signals };
      const scales = {};
      for (const e of layout.elements || []) {
        if (['ring', 'bar', 'particles'].includes(e.type) && typeof e.value === 'string') scales[e.value] = (e.min ?? 0) + ((e.max ?? 100) - (e.min ?? 0)) * 0.6;
      }
      const example = (name) => {
        if (name in values || name.startsWith('media.') || /^(time|date)\b/.test(name)) return;
        values[name] = scales[name] ?? 42;
      };
      for (const e of layout.elements || []) if (typeof e.value === 'string') example(e.value);
      for (const m of JSON.stringify(layout).matchAll(/\{([a-z0-9_.]+)(?::\d)?\}/g)) example(m[1]);
      const box = document.createElement('div');
      box.style.cssText = `position:fixed;left:0;top:0;width:${sw}px;z-index:99999;background:#000`;
      document.body.append(box);
      const d = lcdDesigner({ work: structuredClone(layout), key: `compare-${Math.random()}`, name: 'compare', screen: { w: sw, h: sh, round }, changed() {}, onStructure() {},
        signalItems: () => [], textItems: () => [], unitOf: () => '', values: () => values, signals: () => null, games: () => null, picture: () => null });
      box.append(d.el);
      await document.fonts.ready;
      await new Promise((r) => setTimeout(r, 300));
      d.refresh();
      const svg = /** @type {SVGSVGElement} */ (box.querySelector('svg.dz-art'));
      // The drawing as an image of the screen's size.
      const xml = new XMLSerializer().serializeToString(svg).replace('<svg', `<svg width="${sw}" height="${sh}"`);
      const fontUrl = '/fonts/barlow-semibold.ttf';
      const font = btoa(String.fromCharCode(...new Uint8Array(await (await fetch(fontUrl)).arrayBuffer())));
      const withFont = xml.replace(/(<svg[^>]*>)/, `$1<style>@font-face{font-family:"Candela Screen";font-weight:600;src:url(data:font/ttf;base64,${font})}</style>`);
      // A round screen shows nothing past its edge: both are cut the same.
      const draw = async (src) => { const img = new Image(); img.src = src; await img.decode(); const c = new OffscreenCanvas(sw, sh); const g = c.getContext('2d'); g.fillStyle = '#000'; g.fillRect(0, 0, sw, sh); if (round) { g.beginPath(); g.ellipse(sw / 2, sh / 2, sw / 2, sh / 2, 0, 0, Math.PI * 2); g.clip(); } g.drawImage(img, 0, 0, sw, sh); return g; };
      const a = await draw(URL.createObjectURL(new Blob([withFont], { type: 'image/svg+xml' })));
      const b = await draw(`data:image/jpeg;base64,${jpeg}`);
      const pa = a.getImageData(0, 0, sw, sh).data, pb = b.getImageData(0, 0, sw, sh).data;
      let off = 0;
      for (let i = 0; i < pa.length; i += 4) if (Math.max(Math.abs(pa[i] - pb[i]), Math.abs(pa[i + 1] - pb[i + 1]), Math.abs(pa[i + 2] - pb[i + 2])) > 48) off++;
      // Side by side, for a look.
      const c = new OffscreenCanvas(sw * 2 + 8, sh);
      const g = c.getContext('2d');
      g.fillStyle = '#808080'; g.fillRect(0, 0, c.width, c.height);
      g.drawImage(a.canvas, 0, 0); g.drawImage(b.canvas, sw + 8, 0);
      const png = await c.convertToBlob({ type: 'image/png' });
      const bytes = new Uint8Array(await png.arrayBuffer());
      let bin = ''; for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
      box.remove();
      return { off: off / (sw * sh), png: btoa(bin) };
    }, { layout: preset.layout, sw, sh, jpeg: jpeg.toString('base64'), round: preset.shape === 'round' });
    results.push({ scheme, id: preset.id, off: diff.off });
    if (out) { mkdirSync(out, { recursive: true }); writeFileSync(join(out, `${preset.id}-${scheme}.png`), Buffer.from(diff.png, 'base64')); }
  }
  await page.close();
}
await browser.close();
for (const r of results) console.log(`${r.scheme.padEnd(5)} ${r.id.padEnd(22)} ${(r.off * 100).toFixed(1).padStart(5)} % of the pixels differ`);
const worst = results.reduce((m, r) => Math.max(m, r.off), 0);
console.log(`${results.length} pictures; the most: ${(worst * 100).toFixed(1)} %`);
