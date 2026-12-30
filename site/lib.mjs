// Small helpers of the site's builder: text, links, and the pages listed in docs/SUMMARY.md.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export { DISCORD, PUBLIC, SOURCE as GITHUB } from '../web/demo/public.js';
import { PUBLIC, SOURCE } from '../web/demo/public.js';
/** Where the site is. */
export const ORIGIN = 'https://candelapc.com';
/** One of two texts: what the site says once the repository is public, and what it says until then. Both are asked for, so both stay translated. @param {string} then @param {string} now */
export const either = (then, now) => (PUBLIC ? then : now);
/** An address, or nothing where it leads into a repository that isn't public yet. @param {string} u */
export const reachable = (u) => (PUBLIC || !u.startsWith(SOURCE) ? u : '');

export const SITE = path.dirname(fileURLToPath(import.meta.url));
export const REPO = path.dirname(SITE);
/** The licence and the notices as the site has them: with an ending, so that a browser shows them. */
export const LEGAL = { LICENSE: 'LICENSE.txt', NOTICE: 'NOTICE.txt', 'THIRD-PARTY-NOTICES.md': 'THIRD-PARTY-NOTICES.txt' };
export const read = (p) => fs.readFileSync(path.join(REPO, p), 'utf8');
export const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
/** A heading's address, as GitHub makes it. */
export const slug = (s) => s.toLowerCase().replace(/[^\p{L}\p{N}\s_-]/gu, '').trim().replace(/\s/g, '-');

/** The pages of docs/SUMMARY.md that belong on the site: [{ group, title, src, url, depth }]. */
export function pages() {
  const out = []; let group = '';
  for (const line of read('docs/SUMMARY.md').split('\n')) {
    const h = line.match(/^# (.+)/); if (h) { group = h[1]; continue; }
    const m = line.match(/^(\s*)- \[(.+?)\]\((.+?)\)/); if (!m) continue;
    const [, pad, title, src] = m;
    if (src === 'develop/README.md') continue;
    const dev = /^(develop|makers)\//.test(src);
    const name = src.replace(/^(guide|develop)\//, '').replace(/README\.md$/, '').replace(/\.md$/, '/').replace(/^makers\/$/, 'makers/');
    const url = src === 'develop/architecture.md' ? 'dev/structure/' : (dev ? 'dev/' : 'docs/') + name;
    out.push({ group: group === 'Reference and background' ? 'HTTP API' : group, title: src === 'develop/architecture.md' ? 'Structure' : title, src: 'docs/' + src, url, depth: pad.length / 2, dev });
  }
  return out;
}

/** The headings of a Markdown page, without those in code. */
export function headings(src) {
  const out = []; let code = false;
  for (const l of read(src).split('\n')) {
    if (/^\s*(```|~~~)/.test(l)) code = !code;
    const m = !code && l.match(/^(#{1,3}) (.+)/);
    if (m) out.push([m[1].length, m[2].replace(/\[(.+?)\]\(.+?\)/g, '$1').replace(/[*`]/g, '')]);
  }
  return out;
}

const drawings = JSON.parse(fs.readFileSync(path.join(SITE, 'data/drawings.json'), 'utf8'));
// The graphics card is the demo's own, as the program drew it when the demo was recorded.
{
  const find = (o, key) => { if (!o || typeof o !== 'object') return null; if (o[key]) return o[key]; for (const v of Object.values(o)) { const r = find(v, key); if (r) return r; } return null; };
  const { is: card } = find(JSON.parse(fs.readFileSync(path.join(SITE, '../web/demo/data/api.json'), 'utf8')), '/api/devices/virtual%3Agpu/drawing');
  drawings.gpu = {
    size: card.size_mm, leds: card.leds.map((l) => [l.x, l.y, l.w, l.h, l.shape === 'rect' ? 1 : 0, l.zone]),
    paths: card.paths.filter((p) => p.lod <= 2).map((p) => [p.role === 'detail' ? 'line' : p.role, p.d, p.zone]),
  };
}
export { drawings };
/** A device's line drawing. The LEDs are painted over it in the browser (static/lights.js). */
export function drawing(name, { zones = null, view = null, cls = '', style = '', label = '', text = '' } = {}) {
  const d = drawings[name], v = view || [0, 0, ...d.size];
  const art = d.paths.filter((p) => !zones || p[2] == null || zones.includes(p[2])).map(([role, p]) => `<path class="d-${role}" d="${p}"/>`).join('');
  const lcd = d.screen ? `<text class="d-lcd" x="${d.screen[0] + d.screen[2] / 2}" y="${d.screen[1] + d.screen[3] / 2}" data-size="${d.screen[2]}" style="font-size:${(d.screen[2] * 0.42).toFixed(1)}px">61°</text>` : '';
  return `<div class="dev ${cls}" data-dev="${name}"${zones ? ` data-zones="${zones.join(' ')}"` : ''} data-view="${v.join(' ')}" style="aspect-ratio:${v[2]}/${v[3]};${style}"${label ? ` role="img" aria-label="${esc(label)}"` : ' aria-hidden="true"'}><svg viewBox="${v.join(' ')}" aria-hidden="true">${art}${lcd}</svg>${text}</div>`;
}
