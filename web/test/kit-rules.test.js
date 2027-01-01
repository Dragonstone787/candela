// The rules of the kit and the Lit pages (docs/develop/website-kit.md),
// checked in their source: every colour comes from a role token of the theme,
// each role is set for the light and the dark theme, and no template sets a
// style attribute, which the content security policy blocks.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';

const WEB = new URL('../', import.meta.url);
const read = (/** @type {string} */ path) => readFileSync(new URL(path, WEB), 'utf8');
const uncommented = (/** @type {string} */ css) => css.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, ' '));

/**
 * The custom properties a block of css/tokens.css sets: from its opening line (as
 * it stands) to the closing brace at the same indent.
 * @param {string} css @param {string} opener
 */
function tokens(css, opener) {
  const lines = css.split('\n');
  const start = lines.indexOf(opener);
  assert.ok(start >= 0, `tokens.css has no block “${opener.trim()}”`);
  const end = `${opener.match(/^\s*/)?.[0]}}`;
  const names = new Set();
  for (let i = start + 1; i < lines.length && lines[i] !== end; i++) {
    for (const m of lines[i].matchAll(/(--[\w-]+)\s*:/g)) names.add(m[1]);
  }
  return names;
}

test('each colour role is set for the light theme, the dark theme and a dark system theme', () => {
  const css = uncommented(read('css/tokens.css'));
  const light = tokens(css, ':root, [data-theme="light"] {');
  const themes = {
    dark: tokens(css, '[data-theme="dark"] {'),
    'dark system theme': tokens(css, '  :root:not([data-theme="light"]) {'),
  };
  assert.ok(light.size > 70, `the light block looks wrong: ${light.size} roles`);
  for (const [name, set] of Object.entries(themes)) {
    // A role derived from another (color-mix of --accent) is set again in each
    // theme: a custom property inherits as computed where it was set.
    assert.deepEqual([...light].filter((t) => !set.has(t)), [], `set for light, not for the ${name}`);
    assert.deepEqual([...set].filter((t) => !light.has(t)), [], `set for the ${name}, not for light`);
  }
});

/** Properties that take a colour, alone or with a width and a style. */
const COLOUR = /^(color|background(-color)?|border(-(top|right|bottom|left|block|inline)(-(start|end))?)?(-color)?|outline(-color)?|box-shadow|text-shadow|fill|stroke|caret-color|accent-color|text-decoration(-color)?|column-rule(-color)?|scrollbar-color)$/;
/**
 * What else such a value may hold besides var(), numbers and lengths; the system
 * colours are for forced colours (a Windows contrast theme), where the roles are gone.
 */
const WORDS = new Set(['transparent', 'currentcolor', 'inherit', 'initial', 'unset', 'revert', 'none', 'solid', 'dashed', 'dotted', 'double', 'inset', 'auto', '!important',
  'canvas', 'canvastext', 'highlight', 'highlighttext', 'mark', 'marktext', 'graytext', 'linktext', 'buttonface', 'buttontext', 'buttonborder']);

/**
 * What breaks the colour rules in a sheet: literal colours, mixes, gradients,
 * glow or blur, and colours that aren't role tokens.
 * @param {string} sheet
 */
function colourProblems(sheet) {
  const css = uncommented(sheet);
  const bad = [];
  for (const [, prop, raw] of css.matchAll(/[{;]\s*((?:--)?[a-z][\w-]*)\s*:\s*([^;{}]*)/gi)) {
    const value = raw.trim();
    if (/#[0-9a-f]{3,8}\b|\b(rgba?|hsla?|hwb|lab|lch|oklab|oklch|color|color-mix|light-dark|[a-z-]*gradient|drop-shadow|blur)\(/i.test(value)) {
      bad.push(`${prop}: ${value}`);
      continue;
    }
    if (!COLOUR.test(prop)) continue;
    const bare = value.replace(/var\((?:[^()]|\([^()]*\))*\)/g, ' ');
    const words = bare.split(/[\s,/]+/).filter(Boolean);
    if (words.some((w) => !WORDS.has(w.toLowerCase()) && !/^[-+]?[\d.]/.test(w))) bad.push(`${prop}: ${value}`);
    // A soft shadow is a token (--shadow-pop); the kit draws only hard lines with one (a ring, a bar).
    else if (/shadow$/.test(prop) && bare.split(',').some((one) => Number.parseFloat(one.trim().split(/\s+/).filter((w) => /^[-+]?[\d.]/.test(w))[2] ?? '0') !== 0)) {
      bad.push(`${prop}: ${value}`);
    }
  }
  return bad;
}

test('kit.css takes every colour and shadow from a role token: no literal colours, mixes, gradients, glow or blur', () => {
  assert.deepEqual(colourProblems(read('kit.css')), []);
});

/** Every sheet under css/ (the components' own, js/kit's, and the pages'), by its path from web/. @param {string} dir @returns {string[]} */
function sheets(dir = 'css') {
  return readdirSync(new URL(`${dir}/`, WEB), { withFileTypes: true })
    .flatMap((e) => (e.isDirectory() ? sheets(`${dir}/${e.name}`) : e.name.endsWith('.css') ? [`${dir}/${e.name}`] : []));
}

test('the components’ own sheets (css/) follow the same colour rules', () => {
  // css/tokens.css is where the roles get their colours; css/safety.css writes the
  // banner's and the QR plate's out, as a theme can set every role (checked below).
  const all = sheets().filter((p) => p !== 'css/tokens.css' && p !== 'css/safety.css');
  assert.ok(['graph', 'device-art', 'popover'].every((c) => all.includes(`css/kit/${c}.css`)), `found: ${all.join(', ')}`);
  const bad = all.flatMap((p) => colourProblems(read(p)).map((b) => `${p}: ${b}`));
  // The one use of a blur: over the stand-in of private text. The one gradient is
  // a mask, no colour: the navigation's lower edge fades while more of it lies below.
  assert.deepEqual(bad, ['css/kit/secret.css: filter: blur(4px)', 'css/shell.css: mask-image: linear-gradient(to bottom, #000 calc(100% - 32px), transparent)']);
});

test('the safety layer writes out Candela’s problem colours, readable in light and dark, and the QR code’s plate', () => {
  const css = uncommented(read('css/safety.css'));
  const tokens = uncommented(read('css/tokens.css'));
  /** The value of a role in a block of tokens.css. @param {string} opener @param {string} role */
  const token = (opener, role) => {
    const block = tokens.slice(tokens.indexOf(opener));
    return block.match(new RegExp(`--${role}:\\s*(#[0-9a-f]{6})`, 'i'))?.[1].toLowerCase();
  };
  /** The colours a safety rule sets, in order: background, border, text. @param {string} selector */
  const colours = (selector) => {
    const at = css.indexOf(selector);
    assert.ok(at >= 0, `safety.css has no rule ${selector}`);
    const body = css.slice(css.indexOf('{', at) + 1, css.indexOf('}', at));
    return [...body.matchAll(/#[0-9a-f]{6}\b/gi)].map((m) => m[0].toLowerCase());
  };
  const light = [token(':root, [data-theme="light"] {', 'bad'), token(':root, [data-theme="light"] {', 'on-bad')];
  const dark = [token('[data-theme="dark"] {', 'bad'), token('[data-theme="dark"] {', 'on-bad')];
  assert.deepEqual(colours('[data-part="safety"], [data-part="safety"] .kit-banner-body {'), [light[0], light[0], light[1]]);
  assert.deepEqual(colours(':root[data-theme="dark"] :is('), [dark[0], dark[0], dark[1]]);
  assert.deepEqual(colours(':root:not([data-theme="light"]) :is('), [dark[0], dark[0], dark[1]]);
  const lum = (/** @type {string} */ hex) => {
    const [r, g, b] = [1, 3, 5].map((i) => Number.parseInt(hex.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  // The QR code's plate: Candela Light's page, line and text.
  const plate = (/** @type {string} */ role) => token(':root, [data-theme="light"] {', role);
  assert.deepEqual(colours('[data-part="qr"][data-theme="light"] {'), [plate('canvas'), plate('line')]);
  assert.deepEqual(colours('[data-part="qr"][data-theme="light"] path {'), [plate('text')]);
  for (const [bg, fg] of [light, dark, [plate('canvas'), plate('text')]]) {
    const [hi, lo] = [lum(String(bg)), lum(String(fg))].sort((a, b) => b - a);
    assert.ok((hi + 0.05) / (lo + 0.05) >= 4.5, `${fg} on ${bg}`);
  }
  // Nothing in it reads a custom property, which a theme could set.
  assert.doesNotMatch(css, /var\(/);
});

/** Every module of the website (js/), by its path from web/. @param {string} dir @returns {string[]} */
function modules(dir = 'js') {
  return readdirSync(new URL(`${dir}/`, WEB), { withFileTypes: true })
    .flatMap((e) => (e.isDirectory() ? modules(`${dir}/${e.name}`) : e.name.endsWith('.js') ? [`${dir}/${e.name}`] : []));
}

test('Lit code sets no style attribute and uses neither styleMap nor unsafeHTML', () => {
  const lit = modules().filter((p) => /from '(\.\.?\/)+(base\/)?lit\.js'|from '\.\/lit\.js'|from '\.\.\/base\/lit\.js'/.test(read(p)) || p.startsWith('js/kit/') || p.startsWith('js/base/'));
  assert.ok(lit.includes('js/pages/kit.js') && lit.includes('js/kit/slider.js'), `found: ${lit.join(', ')}`);
  const bad = [];
  for (const p of lit) {
    read(p).split('\n').forEach((line, i) => {
      const code = line.replace(/\/\/.*$/, '');
      // `.style=${…}` (a property, through the CSSOM) is fine; `style=` (the attribute) is blocked.
      if (/(?<![.\w-])style=/.test(code) || /\b(styleMap|unsafeHTML|unsafeSVG|unsafeCSS)\b/.test(code)) bad.push(`${p}:${i + 1}: ${line.trim()}`);
    });
  }
  assert.deepEqual(bad, []);
});

// --accent is made for areas (a button, a selection); text and small signs on the
// page take --accent-text, which stays readable with a light accent of one's own.
test('text and signs take the accent’s text colour, never the area’s', () => {
  const all = ['kit.css', 'style.css', ...sheets().filter((p) => p !== 'css/tokens.css' && p !== 'css/safety.css')];
  const bad = all.flatMap((p) => [...uncommented(read(p)).matchAll(/(?<![\w-])color\s*:\s*var\(--accent\)/g)].map((m) => `${p}: ${m[0]}`));
  assert.deepEqual(bad, []);
});

// Pause promises that what stops can go on later: a button that stops for good
// (a stress test, a capture) shows the stop sign.
test('a Stop button shows the stop sign, not pause', () => {
  const bad = [];
  for (const p of modules()) {
    read(p).split('\n').forEach((line, i) => {
      if (/icon(=|: )["']?pause\b|'pause'/.test(line) && /\bstop/i.test(line)) bad.push(`${p}:${i + 1}: ${line.trim()}`);
    });
  }
  assert.deepEqual(bad, []);
});

// touch-action turns off the browser's own panning and zooming where it is set:
// only on what a finger drags (plan 5.4), never on a page or a list. A graph's
// plot keeps the page's scrolling up and down, and takes the sideways drag. The
// Profiles sheet's look only shows, so it gives the panning back (auto); the lighting
// canvas gives the page's scrolling back while all of it shows, but for what is dragged.
test('the kit’s sheets set touch-action only on what a finger drags', () => {
  const allowed = new Set(['.kit-colour-area', '.kit-sheet-handle', '.kit-graph-plot', '.home-grip', '.pfr-grip', '.gl-grip', '.edge-knob', '.eq-handle', 'cd-shape-area[data-touch] canvas', '.pf-stage-box .stage', '.lt-stage > .stage.at-fit', '.lt-stage > .stage.editable .dev-box',
    '.atl-scale', '.atl-end', '.atl-name', '.atl-bar', '.atl-head', '.anim-origin', '.anim-draw-canvas', '.lvb-handle', '.pat-canvas', '.pat-thumb',
    '.shp-canvas', '.atl-key', '.crv-svg']);
  const found = [];
  for (const sheet of ['kit.css', ...sheets()]) {
    for (const [, selector, body] of uncommented(read(sheet)).matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      if (/(^|[;\s])touch-action\s*:/.test(body)) found.push(...selector.split(',').map((s) => s.trim()));
    }
  }
  assert.deepEqual(found.filter((s) => !allowed.has(s)), [], 'touch-action on something a finger doesn’t drag');
});
