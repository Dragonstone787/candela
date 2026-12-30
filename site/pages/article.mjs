import fs from 'node:fs';
import path from 'node:path';
import { DISCORD, GITHUB, LEGAL, PUBLIC, REPO, either, esc, pages, reachable, read } from '../lib.mjs';
import { markdown } from '../markdown.mjs';
import { svg, titleOf } from './layout.mjs';
import { language, sourceOf, spaced, t } from '../i18n.mjs';

const ends = (url, dev) => { const l = pages().filter((p) => p.dev === dev), i = l.findIndex((p) => p.url === url), a = l[i - 1], b = l[i + 1]; return `<nav class="ends" lang="${language()}" aria-label="${t('Next pages')}">${a ? `<a href="~/${a.url}"><span>${t('Before')}</span>${esc(titleOf(a))}</a>` : '<i></i>'}${b ? `<a href="~/${b.url}"><span>${t('Next')}</span>${esc(titleOf(b))}</a>` : ''}</nav>`; };
/** A page of the guide that isn't translated yet says so, under its title. */
const said = (p, body) => { const { file, translated } = sourceOf(p.src); return { english: !translated, file, text: translated || p.dev ? body : body.replace(/<h1( id="[^"]*")?>.*?<\/h1>/, (_, at) => `<h1${at} lang="${language()}">${esc(titleOf(p))}</h1><p class="only" lang="${language()}">${t('This page is only in English so far.')}</p>`) }; };
/** The pages that send one to the download, the code or the issues say that these aren't there yet. */
const early = (p, html) => { const note = `<div class="note" lang="${language()}"><p>${t("Candela isn't out yet. The download and the code come to GitHub with the first public version. Until then you can ask on {a}Discord{/a}.", { a: `<a href="${DISCORD}">`, '/a': '</a>' })}</p></div>`; return PUBLIC || !/\/(install-\w+|faq|troubleshooting|building)\.md$/.test(p.src) ? html : html.replace('</h1>', `</h1>\n${note}`); };
const wrap = (p, body) => ((s) => ({ english: s.english, body: `<article class="text">${early(p, s.text)}${either(`<p class="edit" lang="${language()}"><a href="${GITHUB}/edit/main/${s.file}">${t('Edit this page')}</a></p>`, '')}${ends(p.url, p.dev)}</article>`, toc: [...body.matchAll(/<h2 id="([^"]+)">(.*?)<\/h2>/g)].map((m) => [m[1], m[2].replace(/<.*?>/g, '').replace(/&#?\w+;/g, "'")]) }))(said(p, body));

/** A page as it stands in docs/. Its pictures are in docs/images/, which the site has as images/. */
export function real(p) {
  const file = sourceOf(p.src).file, at = (u) => { if (/^https?:/.test(u)) return reachable(u); const [f, h] = u.split('#'), src = f ? path.posix.join(path.posix.dirname(p.src), f) : p.src, to = pages().find((x) => x.src === src); const on = src === 'docs/README.md' ? '~/docs/' : LEGAL[src] ? '~/' + LEGAL[src] : to ? '~/' + to.url : reachable(`${GITHUB}/blob/main/${src}`); return on && on + (h ? '#' + h : ''); };
  const picture = (u) => '~/' + path.posix.join(path.posix.dirname(p.src), u).replace('docs/', '');
  picture.size = (u) => { const [w, h] = webp(path.posix.join(path.posix.dirname(p.src), u)); return ` width="${w}" height="${h}"`; };
  const out = markdown(read(file), { href: at, picture, space: spaced, code: (lang, text) => `<figure class="code"><button type="button" class="tool" data-copy>${svg('copy')}${t('Copy')}</button><pre tabindex="0"><code>${text.split('\n').map((l) => `<span class="l">${esc(l) || ' '}</span>`).join('\n')}</code></pre></figure>` });
  return wrap(p, out.replace(/<\/h1>\n<p>/, '</h1>\n<p class="first">'));
}
/** A WebP's width and height, from its header. */
function webp(file) { const b = fs.readFileSync(path.join(REPO, file)), k = b.toString('latin1', 12, 16); return k === 'VP8X' ? [b.readUIntLE(24, 3) + 1, b.readUIntLE(27, 3) + 1] : k === 'VP8L' ? [(b.readUInt32LE(21) & 0x3fff) + 1, ((b.readUInt32LE(21) >> 14) & 0x3fff) + 1] : [b.readUInt16LE(26) & 0x3fff, b.readUInt16LE(28) & 0x3fff]; }

/** Files as a tree; + is new, ~ is changed. */
export function tree(files) {
  const root = {}; for (const [k, f] of files) { let n = root; const ps = f.split('/'); ps.forEach((s, i) => { n = n[s] ||= i === ps.length - 1 && s ? { $: k } : {}; }); }
  const show = (n) => `<ul>${Object.entries(n).filter(([k]) => k && k !== '$').map(([k, v]) => { let name = k, x = v; while (!x.$ && Object.keys(x).length === 1 && Object.keys(x)[0] && !Object.values(x)[0].$) { const [a, b] = Object.entries(x)[0]; name += '/' + a; x = b; } return x.$ ? `<li class="${x.$ === '+' ? 'new' : 'changed'}">${svg('file')}<code>${esc(name)}</code><span>${x.$ === '+' ? 'new' : 'changed'}</span></li>` : `<li>${svg('folder')}<code>${esc(name)}</code>${show(x)}</li>`; }).join('')}</ul>`;
  return `<div class="tree">${show(root)}</div>`;
}
