// @ts-check
// A theme's own CSS (Candela-format themes; docs/develop/website-kit.md, "A theme's own CSS"): made
// unable to load anything, kept inside the `theme` cascade layer, and applied in a
// constructed sheet.
//
// Ported almost as is from T3 Code (at 8d1497d4, MIT, © 2026 T3 Tools Inc.; see
// THIRD-PARTY-NOTICES.md): `apps/web/src/themeCss.ts`, which cleans and applies
// it, and the text checks it uses from `packages/shared/src/themeCss.ts`
// (`themeCssValueFetches`, `themeCssWithoutDeclarations` and, for the service's
// early feedback, `themeCssLoadsRemoteFiles`). The service runs the same text
// check before it keeps a theme (crates/candela-daemon/src/themes/css.rs); this
// one is the guard, and the content security policy is the second wall.
//
// Theme CSS must not fetch: a url() on an attribute selector can send what is on
// screen to another host. The browser parses the text first, so the checks see
// normalized values, and CSS escapes in a function name can't dodge them.
//
// What Candela adds: the text goes inside `@layer theme { … }`, the last of
// Candela's layers (web/app.css), so its rules override Candela's own but never
// the safety layer, and layers the theme declares become sub-layers of `theme`.
// A stray `}` would close that layer early and leave rules outside it, so a text
// that parses to anything but the one layer is not applied.

import { messages } from '../lib/i18n.js';

const tr = messages('shell.look-css', {
  braces: 'A closing brace “}” has no opening one, so some rules would reach past the theme’s layer.',
  notRead: 'It can’t be read: {why}',
});

/* ─── Text checks (packages/shared/src/themeCss.ts) ─── */

const FETCHES_BY_STRING = /image-set\(|\bsrc\(/i;
// Only CSS whitespace may come first. \s also matches U+00A0, which makes the address relative.
const URL_NOT_LOCAL = /url\((?![ \t\n\f\r]*["']?(?:data:|#))/i;
// Read tokens left to right, as CSS does: a url( or /* inside a string loads nothing, and a quote
// in an unquoted url( or after a backslash is not a string. A quoted url() that is not data: or #id
// keeps `url(` for the check.
const ESCAPE = String.raw`\\(?:(?:[0-9a-fA-F]{6}|[0-9a-fA-F]{1,5}(?![0-9a-fA-F]))(?:\r\n|[\n\r\f])?|\r\n|[^0-9a-fA-F])`;
const STRING = String.raw`"(?:${ESCAPE}|[^"\\\n\r\f])*"|'(?:${ESCAPE}|[^'\\\n\r\f])*'`;
const URL_OR_STRING = String.raw`url\((?![ \t\n\f\r]*["'])([^)]*)|url\([ \t\n\f\r]*(${STRING})|${STRING}|${ESCAPE}`;
const CSS_TOKENS = new RegExp(String.raw`\/\*[\s\S]*?\*\/|${URL_OR_STRING}`, 'gi');

/**
 * The code with its strings and comments removed, keeping `url(` where a quoted url() can load a
 * file. A declaration value keeps a comment that holds an escape. In a stylesheet an unquoted url()
 * is judged by its address too.
 * @param {string} code @param {boolean} stylesheet
 */
function withoutStrings(code, stylesheet) {
  return code.replace(CSS_TOKENS, (token, /** @type {string | undefined} */ address, /** @type {string | undefined} */ urlString) => {
    const url = stylesheet ? (address ?? urlString) : urlString;
    if (url !== undefined) {
      return /^[ \t\n\f\r]*["']?(?:data:|#)/i.test(url) ? '' : 'url(';
    }
    if (token.startsWith('/*')) {
      if (stylesheet) return '';
      return token.includes('\\') ? token : ' ';
    }
    return /^["']/.test(token) ? '' : token;
  });
}

/** @param {string} code */
function fetchesOutsideStrings(code) {
  return FETCHES_BY_STRING.test(code) || URL_NOT_LOCAL.test(code);
}

/**
 * Whether one declaration value can load a remote file. Such declarations are dropped.
 * Values with var() can keep escapes that spell `var` or `url`. Refuse escapes that survive
 * removing plain strings and local quoted url() values.
 * @param {string} value
 */
export function valueFetches(value) {
  const code = withoutStrings(value, false);
  return code.includes('\\') || fetchesOutsideStrings(code);
}

const WHITESPACE = String.raw`[ \t\n\f\r]`;
const NAME_ESCAPE = String.raw`\\(?:[0-9a-fA-F]{1,6}(?:\r\n|${WHITESPACE})?|[^\n\r\f0-9a-fA-F])`;
const NAME = String.raw`(?:${NAME_ESCAPE}|[-\w\u0080-￿])+`;
const BLOCK_TOKENS = new RegExp(String.raw`\/\*[\s\S]*?(?:\*\/|$)|${STRING}|(${NAME})(\()?|[()[\]{};]`, 'g');
// An unquoted url() is one token: quotes, comments and brackets inside it are part of the address.
const UNQUOTED_URL = new RegExp(String.raw`(?!${WHITESPACE}*["'])(?:${NAME_ESCAPE}|[^)])*\)?`, 'y');
const NAME_ESCAPES = new RegExp(String.raw`\\(?:([0-9a-fA-F]{1,6})(?:\r\n|${WHITESPACE})?|([^]))`, 'g');
/** @type {Record<string, string>} */
const CLOSERS = { '(': ')', '[': ']', '{': '}' };

/** @param {string} name */
const isUrlFunction = (name) => name
  .replace(NAME_ESCAPES, (_, /** @type {string | undefined} */ hex, /** @type {string | undefined} */ char) => (
    hex ? String.fromCodePoint(Math.min(Number.parseInt(hex, 16), 0x10ffff)) : (char ?? '')))
  .toLowerCase() === 'url';

/**
 * The CSS without the declarations that `drop` refuses, asked only for text that could load a
 * remote file. A browser hides a var() shorthand's text once a later declaration overrides one of
 * its longhands, so only the source has it. Brackets are tracked as the CSS parser does; an unsure
 * split is left out, so one candidate can hold several declarations or rules.
 * @param {string} css @param {(candidate: string) => boolean} drop
 */
export function withoutDeclarations(css, drop) {
  let kept = '';
  /** @type {string[]} */
  const open = [];
  let start = 0;
  const cut = (/** @type {number} */ end) => {
    const text = css.slice(start, end);
    const candidate = text.includes('\\') || fetchesOutsideStrings(text);
    kept += (candidate && drop(text) ? '' : text) + css.slice(end, end + 1);
    start = end + 1;
  };
  BLOCK_TOKENS.lastIndex = 0;
  for (let match = BLOCK_TOKENS.exec(css); match; match = BLOCK_TOKENS.exec(css)) {
    const [token, name, paren] = match;
    if (name !== undefined) {
      if (!paren) continue;
      UNQUOTED_URL.lastIndex = BLOCK_TOKENS.lastIndex;
      const url = isUrlFunction(name) && UNQUOTED_URL.test(css);
      if (url) BLOCK_TOKENS.lastIndex = UNQUOTED_URL.lastIndex;
      else open.push(')');
    } else if (token in CLOSERS && (token !== '{' || open.length > 0)) {
      open.push(CLOSERS[token] ?? '');
    } else if (token === open.at(-1)) {
      open.pop();
    } else if (open.length === 0 && (token === ';' || token === '{' || token === '}')) {
      cut(match.index);
    }
  }
  cut(css.length);
  return kept;
}

/**
 * A text check for early feedback (the service's, in Rust; here for its tests). CSS escapes can
 * dodge it; the check after parsing is the guard.
 * @param {string} css
 */
export function loadsRemoteFiles(css) {
  const code = withoutStrings(css, true);
  return /@import/i.test(code) || fetchesOutsideStrings(code);
}

/* ─── After parsing (apps/web/src/themeCss.ts) ─── */

/** @typedef {Pick<CSSStyleSheet, 'cssRules' | 'deleteRule'>} RuleParent */

/**
 * @keyframes also has both members, but its deleteRule takes a keyframe selector.
 * @param {CSSRule} rule @returns {rule is CSSRule & RuleParent}
 */
const isRuleParent = (rule) => 'cssRules' in rule && 'deleteRule' in rule && !(rule instanceof CSSKeyframesRule);

/**
 * A shorthand holding var() leaves its longhands reading "" until substitution.
 * item(), not indexing: Chromium's CSSPositionTryDescriptors returns undefined by index.
 * @param {CSSStyleDeclaration} style
 */
function pendingLonghands(style) {
  return Array.from({ length: style.length }, (_, index) => style.item(index)).filter(
    (property) => !property.startsWith('--') && style.getPropertyValue(property) === '',
  );
}

/**
 * Every declaration block the browser finds in `text`, parsed apart from the theme sheet.
 * Candela parses it inside a layer, as it is applied: there an import rule is no rule, and
 * the browser warns of none.
 * @param {string} text
 */
function parsedStyles(text) {
  /** @type {CSSStyleDeclaration[]} */
  const styles = [];
  const collect = (/** @type {CSSRuleList} */ rules) => {
    for (const rule of rules) {
      if ('style' in rule && rule.style instanceof CSSStyleDeclaration) styles.push(rule.style);
      if ('cssRules' in rule && rule.cssRules instanceof CSSRuleList) collect(rule.cssRules);
    }
  };
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(`@layer theme{${text}}`);
  collect(sheet.cssRules);
  return styles;
}

/**
 * Whether `all` holds a value that can fetch (Candela's addition). Chromium 141
 * keeps `all: var(…)` as one declaration that every longhand reads, not as
 * longhands left pending, and its removeProperty("all") takes a longhand set
 * after it instead.
 * @param {CSSStyleDeclaration} style
 */
const allFetches = (style) => valueFetches(style.getPropertyValue('all'));

/**
 * Whether a shorthand that `style` leaves pending can fetch. cssText shows its text until a later
 * declaration overrides one of its longhands; `hiddenFetches` says what to make of one that then
 * does not come back from parsing cssText.
 * @param {CSSStyleDeclaration} style @param {boolean} hiddenFetches
 */
function pendingShorthandFetches(style, hiddenFetches) {
  if (allFetches(style)) return true;
  const pending = pendingLonghands(style);
  if (pending.length === 0) return false;
  const text = style.cssText;
  if (valueFetches(text)) return true;
  if (!hiddenFetches) return false;
  const shown = new Set(parsedStyles(`x{${text}}`).flatMap(pendingLonghands));
  return pending.some((longhand) => !shown.has(longhand));
}

/**
 * The theme's source without the var() shorthands that can fetch, so that none is left for a later
 * declaration to hide. The browser parses each candidate alone, as rules and as a block, so
 * escapes resolve as they will.
 * @param {string} css
 */
function withoutFetchingShorthands(css) {
  return withoutDeclarations(css, (candidate) =>
    [...parsedStyles(candidate), ...parsedStyles(`x{${candidate}}`)].some((style) => pendingShorthandFetches(style, true)));
}

/** @param {CSSRule} rule */
function stripDeclarations(rule) {
  if (!('style' in rule) || !(rule.style instanceof CSSStyleDeclaration)) return false;
  const style = rule.style;
  for (let item = style.length - 1; item >= 0; item--) {
    const property = style.item(item);
    if (valueFetches(style.getPropertyValue(property))) style.removeProperty(property);
  }
  if (pendingShorthandFetches(style, false)) {
    for (const longhand of pendingLonghands(style)) style.removeProperty(longhand);
  }
  // An `all` that removeProperty() couldn't take (see allFetches): the whole block.
  if (allFetches(style)) style.cssText = '';
  return true;
}

/**
 * Keeps only rule shapes it can check, so a new at-rule that fetches is dropped by default.
 * @param {RuleParent} parent
 */
function stripFetches(parent) {
  for (let index = parent.cssRules.length - 1; index >= 0; index--) {
    const rule = parent.cssRules[index];
    if (!rule) continue;
    const hasStyle = stripDeclarations(rule);
    if (rule instanceof CSSKeyframesRule) {
      for (const frame of rule.cssRules) stripDeclarations(frame);
    } else if (isRuleParent(rule)) {
      stripFetches(rule);
    } else if (rule instanceof CSSPropertyRule) {
      // A registered property's initial value is used wherever var() reads it.
      if (valueFetches(rule.initialValue ?? '')) parent.deleteRule(index);
    } else if (
      !hasStyle
      && !(rule instanceof CSSLayerStatementRule)
      // Names a namespace without loading it. CSSOM refuses to delete one while style rules remain.
      && !(rule instanceof CSSNamespaceRule)
    ) {
      parent.deleteRule(index);
    }
  }
}

/* ─── Applying it ─── */

/** Why a theme's CSS was not applied, in words for the Appearance page. */
export class ThemeCssError extends Error {
  name = 'ThemeCssError';
}

/** The sheet the theme's CSS goes in, adopted by the document. @type {CSSStyleSheet | null} */
let themeSheet = null;
let appliedCss = '';

/** The applied rules as text, after cleaning ('' when none is). */
export function appliedThemeCss() {
  return themeSheet ? Array.from(themeSheet.cssRules, (rule) => rule.cssText).join('\n') : '';
}

/**
 * Applies a theme's CSS, or takes it off (''). Throws a {@link ThemeCssError} when the text
 * can't be kept in its layer, and leaves none applied then.
 * @param {string | undefined} css
 */
export function applyThemeCss(css) {
  if (typeof document === 'undefined' || typeof CSSStyleSheet === 'undefined') return;
  const next = css ?? '';
  if (!themeSheet) themeSheet = new CSSStyleSheet();
  // Adopted sheets order after the document's own, and they cannot hold @import. Taken off by
  // Ctrl+Shift+Alt+R (index.html), it is adopted again.
  if (!document.adoptedStyleSheets.includes(themeSheet)) {
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, themeSheet];
  } else if (next === appliedCss) {
    return;
  }
  try {
    if (!next.trim()) {
      themeSheet.replaceSync('');
    } else {
      themeSheet.replaceSync(`@layer theme {\n${withoutFetchingShorthands(next)}\n}`);
      const top = themeSheet.cssRules;
      if (top.length !== 1 || !(top[0] instanceof CSSLayerBlockRule) || top[0].name !== 'theme') {
        throw new ThemeCssError(tr('braces'));
      }
      stripFetches(themeSheet);
    }
  } catch (error) {
    // A half-cleaned sheet can still fetch; leave none applied so the next call retries.
    themeSheet.replaceSync('');
    appliedCss = '';
    throw error instanceof ThemeCssError ? error : new ThemeCssError(tr('notRead', { why: error instanceof Error ? error.message : String(error) }));
  }
  appliedCss = next;
}
