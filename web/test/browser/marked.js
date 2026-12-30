// @ts-check
// A made-up language for the browser tests: every translated text stands between ⟦ and ⟧,
// so a text on the page without them never went through a translation
// (translated.test.js). It is German with the marks: a word without a German
// translation shows in English, without marks, as it would for a German reader.

/** The mark around a text that was translated. */
export const [OPEN, CLOSE] = ['⟦', '⟧'];

/** What wraps each message of a translation's module: a string, or its plural forms. */
const WRAP = `const mark = (m) => (typeof m === 'string' ? '${OPEN}' + m + '${CLOSE}' : Object.fromEntries(Object.entries(m).map(([k, v]) => [k, mark(v)])));
const all = (scopes) => Object.fromEntries(Object.entries(scopes).map(([s, msgs]) => [s, Object.fromEntries(Object.entries(msgs).map(([k, m]) => [k, mark(m)]))]));
export default all({`;

/**
 * Has the page's translations come with their marks, and keeps what is drawn on its
 * canvases (`window.drawnTexts`), which the page's own elements don't have.
 * @param {import('playwright-core').Page} page
 * @param {(url: string) => Promise<string>} file  a file of the website by its address: from the
 *   disk, as a second request for each of them can get stuck when many pages load at once
 */
export async function markTranslations(page, file) {
  await page.addInitScript(() => {
    localStorage.setItem('candela.language', 'de');
    const drawn = /** @type {any} */ (window).drawnTexts = new Set();
    for (const how of /** @type {const} */ (['fillText', 'strokeText'])) {
      const own = CanvasRenderingContext2D.prototype[how];
      CanvasRenderingContext2D.prototype[how] = function (/** @type {string} */ text, /** @type {any[]} */ ...rest) {
        drawn.add(String(text));
        return /** @type {any} */ (own).call(this, text, ...rest);
      };
    }
  });
  await page.route(/\/js\/i18n\/de\/[\w-]+\.js$/, async (route) => {
    const body = await file(route.request().url());
    if (!body.includes('export default {')) throw new Error(`${route.request().url()} isn't one export default {…}`);
    const marked = body.replace('export default {', WRAP).replace(/\};\s*$/, '});\n');
    await route.fulfill({ body: marked, headers: { 'content-type': 'text/javascript', 'cache-control': 'no-store' } });
  });
}

/**
 * Every text of the page that people can read or hear, with what it is: the texts of its
 * elements, the attributes that name them, the help behind each “?”, the choices of each
 * list and menu, and what is drawn on a canvas. Runs in the page.
 * @returns {{ text: string, at: string }[]}
 */
export function textsOnPage() {
  /** @type {Map<string, string>} */
  const found = new Map();
  /** The element's place, short: its parts with a name, from the outside in. @param {Element | null} el */
  const place = (el) => {
    const parts = [];
    for (let e = el; e && e !== document.body && parts.length < 4; e = e.parentElement) {
      const cls = typeof e.className === 'string' ? e.className.split(/\s+/).filter(Boolean)[0] : '';
      if (cls || e.tagName.includes('-') || parts.length === 0) parts.unshift(e.tagName.toLowerCase() + (cls ? `.${cls}` : ''));
    }
    return parts.join(' > ');
  };
  const add = (/** @type {unknown} */ text, /** @type {Element | null} */ el, how = '') => {
    if (typeof text === 'string' && text.trim() && !found.has(text)) found.set(text, place(el) + (how ? ` (${how})` : ''));
  };
  const each = (/** @type {unknown} */ v, /** @type {Element} */ el, /** @type {string} */ how, depth = 0) => {
    if (typeof v === 'string') add(v, el, how);
    else if (Array.isArray(v) && depth < 4) v.forEach((x) => each(x, el, how, depth + 1));
    else if (v && typeof v === 'object' && depth < 4) for (const k of ['label', 'detail', 'desc', 'title', 'group', 'options', 'items']) each(/** @type {any} */ (v)[k], el, how, depth + 1);
  };
  const walk = (/** @type {Element | ShadowRoot} */ root) => {
    const it = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
    for (let n = it.nextNode(); n; n = it.nextNode()) {
      if (n.nodeType === Node.TEXT_NODE) {
        const p = n.parentElement;
        // What is written once and never shown, and what can't be translated.
        if (!p || p.closest('script, style, code, kbd, pre, textarea, [translate="no"]')) continue;
        // (A label's last word stands apart, with its “?”.)
        add(p.closest('.kit-last, .lab-last') ? p.closest('.kit-label, .lab')?.textContent : n.nodeValue, p);
        continue;
      }
      const el = /** @type {any} */ (n);
      if (el.closest('script, style, code, [translate="no"]')) continue;
      for (const a of ['title', 'aria-label', 'placeholder', 'alt', 'aria-description', 'aria-valuetext', 'aria-roledescription']) add(el.getAttribute(a), el, a);
      if (el.localName === 'cd-help') each(el.text, el, 'help');
      if (el.localName === 'cd-select' || el.localName === 'cd-segmented') each(el.options, el, 'choice');
      if (el.localName === 'cd-menu') each(typeof el.items === 'function' ? el.items() : el.items, el, 'menu');
      if (el.shadowRoot) walk(el.shadowRoot);
    }
  };
  walk(document.body);
  add(document.title, null, 'title');
  for (const text of /** @type {any} */ (window).drawnTexts ?? []) add(text, null, 'canvas');
  return [...found].map(([text, at]) => ({ text, at }));
}

/** What is left of a text without its translated parts. @param {string} text */
export function unmarked(text) {
  let depth = 0, out = '';
  for (const c of text) {
    if (c === OPEN) depth += 1;
    else if (c === CLOSE) depth -= 1;
    else if (depth <= 0) out += c;
  }
  return out;
}
