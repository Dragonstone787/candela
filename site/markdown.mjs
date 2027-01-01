// Markdown as the docs use it: headings, paragraphs, lists in lists, tables, code, quotes, pictures for light and dark, links,
// bold, italic and code in a line. The same files are read on GitHub, so nothing here is of the site's own.
import { esc, slug } from './lib.mjs';

/** The text of a line, with its marks. `href` turns a link's address into the site's, or into nothing: then only the link's words are left. */
function inline(text, href) {
  const kept = [], keep = (html) => `\u0001${kept.push(html) - 1}\u0002`;
  const show = (s) => esc(s)
    .replace(/\[((?:[^[\]]|\[[^\]]*\])+)\]\(([^()\s]+(?:\([^()]*\))?)\)/g, (_, n, u) => { const to = href(u.replace(/&amp;/g, '&')); return to ? keep(`<a href="${to}">`) + n + keep('</a>') : n; })
    .replace(/&lt;(https?:\/\/[^\s]+?)&gt;/g, (_, u) => keep(`<a href="${u}">${u}</a>`))
    .replace(/\*\*(.+?)\*\*/g, '<b>$1</b>').replace(/(^|[\s(])[*_]([^*_\s](?:[^*_]*[^*_\s])?)[*_](?=$|[\s).,:;!?])/g, '$1<i>$2</i>');
  let out = show(text.replace(/\\([|*_`[\]<>#])/g, (_, c) => keep(esc(c))).replace(/(`+)(.+?)\1/g, (_, m, c) => keep(`<code>${esc(c.replace(/\u0001(\d+)\u0002/g, (_, i) => (kept[i] === '&gt;' ? '>' : kept[i] === '&lt;' ? '<' : kept[i])))}</code>`)));
  while (/\u0001\d+\u0002/.test(out)) out = out.replace(/\u0001(\d+)\u0002/g, (_, i) => kept[i]);
  return out;
}

const FENCE = /^\s*(```|~~~)\s*(\w*)/, ITEM = /^(\s*)([-*]|\d+\.)(\s+)/, ROW = /^\s*\|/;
/** @param {string} src @param {{ href: (u: string) => string, picture: (u: string) => string, code: (lang: string, text: string) => string, space?: (s: string) => string }} o  `space`: the spaces of the language */
export function markdown(src, { href, picture, code, space = (s) => s }) {
  // A `<br>` at the end of a line, as GitHub reads it, is a line break; any other HTML in a line stays text.
  const text = (ls) => inline(space(ls.map((l) => l.trim().replace(/\s*<br\s*\/?>$/i, '\u0003')).join(' ')), href).replace(/\u0003 ?/g, '<br>');
  const cells = (l) => l.trim().replace(/^\||\|$/g, '').split(/(?<!\\)\|/).map((c) => c.trim());
  const go = (lines) => {
    const out = [];
    for (let i = 0; i < lines.length;) {
      const l = lines[i], f = l.match(FENCE), h = l.match(/^(#{1,4}) (.+)/);
      if (!l.trim()) { i++; continue; }
      if (l.trim().startsWith('<!--')) { while (!lines[i].includes('-->')) i++; i++; continue; }
      if (f) { const pad = l.match(/^\s*/)[0].length, body = []; i++; while (i < lines.length && !lines[i].trim().startsWith(f[1])) body.push(lines[i++].slice(Math.min(pad, lines[i - 1]?.match(/^\s*/)[0].length ?? 0))); i++; out.push(code(f[2], body.join('\n'))); continue; }
      if (h) { const n = h[1].length, plain = space(h[2]).replace(/\[(.+?)\]\(.+?\)/g, '$1').replace(/[*`]/g, ''); out.push(`<h${n} id="${slug(plain)}">${text([h[2]])}</h${n}>`); i++; continue; }
      if (l.trim().startsWith('<picture>')) { let all = ''; do all += lines[i] + ' '; while (!lines[i++].includes('</picture>')); const [dark, light, alt] = [/srcset="([^"]+)"/, /src="([^"]+)"/, /alt="([^"]*)"/].map((r) => all.match(r)?.[1]); out.push(`<figure class="shot"><picture><source srcset="${picture(dark)}" data-dark><img src="${picture(light)}" alt="${alt}" loading="lazy"${size(light)}></picture></figure>`); continue; }
      if (/^\s*</.test(l) && !/^\s*<https?:/.test(l)) throw new Error(`this HTML isn't known here: ${l}`);
      if (/^\s*>/.test(l)) { const q = []; while (i < lines.length && /^\s*>/.test(lines[i])) q.push(lines[i++].replace(/^\s*> ?/, '')); out.push(`<div class="note">${go(q)}</div>`); continue; }
      if (ROW.test(l) && /^\s*\|?[\s:|-]+$/.test(lines[i + 1] ?? '')) {
        const head = cells(l); i += 2; const rows = []; while (i < lines.length && ROW.test(lines[i])) rows.push(cells(lines[i++]));
        out.push(`<div class="scroll"><table>${head.some(Boolean) ? `<thead><tr>${head.map((c) => `<th>${text([c])}</th>`).join('')}</tr></thead>` : ''}<tbody>${rows.map((r) => `<tr>${r.map((c) => `<td>${text([c])}</td>`).join('')}</tr>`).join('')}</tbody></table></div>`); continue;
      }
      const m = l.match(ITEM);
      if (m) {
        const at = m[1].length, ordered = /\d/.test(m[2]), items = [];
        while (i < lines.length) {
          const k = lines[i].match(ITEM); if (!k || k[1].length !== at || /\d/.test(k[2]) !== ordered) break;
          const pad = k[0].length, body = [lines[i++].slice(pad)];
          while (i < lines.length && (lines[i].trim() ? lines[i].match(/^\s*/)[0].length > at || (body.at(-1).trim() && !ITEM.test(lines[i]) && !/^(#|\||>|```)/.test(lines[i])) : (lines[i + 1] ?? '').match(/^\s*/)[0].length > at && (lines[i + 1] ?? '').trim())) body.push(lines[i++].replace(new RegExp(`^\\s{0,${pad}}`), ''));
          items.push(body); while (i < lines.length && !lines[i].trim() && ITEM.test(lines[i + 1] ?? '') && lines[i + 1].match(ITEM)[1].length === at) i++;
        }
        const task = items.every((b) => /^\[[ x]\] /.test(b[0])), start = ordered ? +l.trim().match(/^\d+/)[0] : 1, tag = ordered ? 'ol' : 'ul';
        const inside = (b) => go(b).replace(/^<p>([\s\S]*?)<\/p>/, '$1');
        out.push(task ? `<ul class="checks">${items.map((b) => `<li><label><input type="checkbox"><span>${inside([b[0].slice(4), ...b.slice(1)])}</span></label></li>`).join('')}</ul>` : `<${tag}${start > 1 ? ` start="${start}"` : ''}>${items.map((b) => `<li>${inside(b)}</li>`).join('')}</${tag}>`); continue;
      }
      const p = [l]; i++; while (i < lines.length && lines[i].trim() && !FENCE.test(lines[i]) && !/^(#{1,4} |\s*>|\s*<(picture|!--)|\s*[-*] |\s*1\. )/.test(lines[i]) && !(ROW.test(lines[i]) && ROW.test(lines[i + 1] ?? ''))) p.push(lines[i++]);
      out.push(`<p>${text(p)}</p>`);
    }
    return out.join('\n');
  };
  let size = () => ''; if (picture.size) size = picture.size;
  return go(src.trim().split('\n'));
}
