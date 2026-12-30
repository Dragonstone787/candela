// @ts-check
// Release notes are Markdown: read into blocks and inline pieces (no DOM), which
// the website turns into elements with text only. HTML in the text is never HTML:
// it shows as the characters it is. Links go out only to http, https and mailto
// addresses.

/**
 * @typedef {{ t: 'text', v: string } | { t: 'code', v: string } | { t: 'strong', c: Inline[] }
 *   | { t: 'em', c: Inline[] } | { t: 'link', href: string, c: Inline[] }} Inline
 * @typedef {{ t: 'h', level: number, c: Inline[] } | { t: 'p', c: Inline[] } | { t: 'pre', v: string }
 *   | { t: 'quote', c: Inline[] } | { t: 'hr' } | { t: 'list', ordered: boolean, items: ListItem[] }} Block
 * @typedef {{ c: Inline[], sub: Block | null }} ListItem
 */

/** The longest text read: release notes are a few kilobytes. */
const MAX = 60000;

/**
 * A link's address when it may be followed, else null.
 * @param {string} href
 */
export function safeHref(href) {
  const t = String(href || '').trim();
  return /^(https?:\/\/|mailto:)[^\s<>"]+$/i.test(t) ? t : null;
}

const LIST_RE = /^(\s*)([-*+]|\d{1,3}[.)])\s+(.*)$/;

/**
 * Markdown into blocks: headings (#), paragraphs, lists (one level of nesting;
 * indented lines continue an item), fenced code, quotes and rules.
 * @param {string} src
 * @returns {Block[]}
 */
export function parseMarkdown(src) {
  const lines = String(src ?? '').slice(0, MAX).replace(/\r\n?/g, '\n').split('\n');
  /** @type {Block[]} */
  const out = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) { i++; continue; }
    const fence = /^\s*(```|~~~)/.exec(line);
    if (fence) {
      const body = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith(fence[1])) body.push(lines[i++]);
      i++;
      out.push({ t: 'pre', v: body.join('\n') });
      continue;
    }
    const head = /^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$/.exec(line);
    if (head) { out.push({ t: 'h', level: head[1].length, c: parseInline(head[2]) }); i++; continue; }
    if (/^\s{0,3}([-*_])(\s*\1){2,}\s*$/.test(line)) { out.push({ t: 'hr' }); i++; continue; }
    if (/^\s{0,3}>/.test(line)) {
      const body = [];
      while (i < lines.length && /^\s{0,3}>/.test(lines[i])) body.push(lines[i++].replace(/^\s{0,3}>\s?/, ''));
      out.push({ t: 'quote', c: parseInline(body.join(' ')) });
      continue;
    }
    const item = LIST_RE.exec(line);
    if (item) {
      const [list, next] = readList(lines, i, item[1].length);
      out.push(list);
      i = next;
      continue;
    }
    const para = [];
    while (i < lines.length && lines[i].trim() && !startsBlock(lines[i])) para.push(lines[i++].trim());
    out.push({ t: 'p', c: parseInline(para.join(' ')) });
  }
  return out;
}

/** Whether a line starts a block other than a paragraph. @param {string} line */
function startsBlock(line) {
  return /^\s*(```|~~~)/.test(line) || /^\s{0,3}#{1,6}\s/.test(line) || /^\s{0,3}>/.test(line) || LIST_RE.test(line);
}

/**
 * The list that starts at `start`, its items `indent` spaces in; returns it and the
 * line after it.
 * @param {string[]} lines
 * @param {number} start
 * @param {number} indent
 * @returns {[Block, number]}
 */
function readList(lines, start, indent) {
  const first = /** @type {RegExpExecArray} */ (LIST_RE.exec(lines[start]));
  const ordered = /\d/.test(first[2]);
  /** @type {ListItem[]} */
  const items = [];
  let i = start;
  while (i < lines.length) {
    const m = LIST_RE.exec(lines[i]);
    if (!m || m[1].length !== indent || /\d/.test(m[2]) !== ordered) break;
    const text = [m[3].trim()];
    /** @type {Block | null} */
    let sub = null;
    i++;
    while (i < lines.length) {
      const l = lines[i];
      if (!l.trim()) {
        // A blank line ends the list unless an item of it follows.
        const after = lines.slice(i + 1).find((x) => x.trim());
        const am = after ? LIST_RE.exec(after) : null;
        if (am && am[1].length >= indent) { i++; continue; }
        break;
      }
      const sm = LIST_RE.exec(l);
      if (sm && sm[1].length > indent && !sub) {
        const [list, next] = readList(lines, i, sm[1].length);
        sub = list;
        i = next;
        continue;
      }
      if (sm) break;
      const lead = /** @type {RegExpExecArray} */ (/^\s*/.exec(l))[0].length;
      if (lead <= indent || startsBlock(l)) break;
      text.push(l.trim());
      i++;
    }
    items.push({ c: parseInline(text.join(' ')), sub });
  }
  return [{ t: 'list', ordered, items }, i];
}

/**
 * Inline Markdown: `code`, **strong**, *em* (or _em_), [links](https://…) and bare
 * https:// addresses; anything else stays text.
 * @param {string} src
 * @returns {Inline[]}
 */
export function parseInline(src) {
  /** @type {Inline[]} */
  const out = [];
  let text = '';
  const flush = () => { if (text) { out.push({ t: 'text', v: text }); text = ''; } };
  const s = String(src ?? '');
  let i = 0;
  while (i < s.length) {
    const ch = s[i];
    if (ch === '\\' && i + 1 < s.length && /[\\`*_[\]()#+\-.!<>]/.test(s[i + 1])) { text += s[i + 1]; i += 2; continue; }
    if (ch === '`') {
      const end = s.indexOf('`', i + 1);
      if (end > i) { flush(); out.push({ t: 'code', v: s.slice(i + 1, end) }); i = end + 1; continue; }
    }
    if ((ch === '*' || ch === '_') && s[i + 1] === ch) {
      const end = s.indexOf(ch + ch, i + 2);
      if (end > i + 2) { flush(); out.push({ t: 'strong', c: parseInline(s.slice(i + 2, end)) }); i = end + 2; continue; }
    }
    if ((ch === '*' || ch === '_') && s[i + 1] && s[i + 1] !== ' ' && (ch === '*' || !/\w/.test(s[i - 1] || ''))) {
      let end = i + 1;
      while ((end = s.indexOf(ch, end)) > 0 && s[end + 1] === ch) end += 2;
      if (end > i + 1 && s[end - 1] !== ' ' && (ch === '*' || !/\w/.test(s[end + 1] || ''))) {
        flush(); out.push({ t: 'em', c: parseInline(s.slice(i + 1, end)) }); i = end + 1; continue;
      }
    }
    if (ch === '[') {
      const m = /^\[([^\]]*)\]\(([^()\s]*(?:\([^()\s]*\))?[^()\s]*)(?:\s+"[^"]*")?\)/.exec(s.slice(i));
      if (m) {
        flush();
        const href = safeHref(m[2]);
        const label = parseInline(m[1] || m[2]);
        if (href) out.push({ t: 'link', href, c: label }); else out.push(...label);
        i += m[0].length;
        continue;
      }
    }
    if ((ch === 'h' || ch === 'H') && !/\w/.test(s[i - 1] || '')) {
      const m = /^https?:\/\/[^\s<>"]+/i.exec(s.slice(i));
      if (m) {
        const url = m[0].replace(/[.,;:!?)]+$/, '');
        flush();
        out.push({ t: 'link', href: url, c: [{ t: 'text', v: url }] });
        i += url.length;
        continue;
      }
    }
    text += ch;
    i++;
  }
  flush();
  return out;
}

/**
 * The notes' text without Markdown, for a short preview.
 * @param {string} src
 * @param {number} [max]
 */
export function plainText(src, max = 200) {
  /** @param {Inline[]} c @returns {string} */
  const flat = (c) => c.map((x) => ('v' in x ? x.v : flat(x.c))).join('');
  const parts = [];
  for (const b of parseMarkdown(src)) {
    if (b.t === 'p' || b.t === 'h' || b.t === 'quote') parts.push(flat(b.c));
    else if (b.t === 'list') parts.push(...b.items.map((it) => flat(it.c)));
    if (parts.join(' ').length > max) break;
  }
  const t = parts.join(' ').replace(/\s+/g, ' ').trim();
  return t.length > max ? `${t.slice(0, max - 1).trimEnd()}…` : t;
}
