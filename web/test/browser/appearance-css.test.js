// A theme's custom CSS (js/theme/css.js) and what no theme can undo
// (css/safety.css), in a browser: T3 Code's hostile CSS, which must load nothing
// (any file it tried would be a policy violation); a } that would let rules out
// of the theme's layer; the safety banner and the QR code's plate under a theme
// that tries everything to hide or recolour them, read from the screen's pixels;
// the Custom CSS switch; and the ways back from a theme that makes the website
// hard to use: ?safe and Ctrl+Shift+Alt+R. Every console error or warning,
// uncaught error, policy violation or request the pretend service doesn't answer
// fails a test.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { reply, skipReason, start, until } from './harness.js';
import { byId, openSheet, PAGE, READY, service } from './appearance-service.js';

const skip = await skipReason();
const cases = JSON.parse(readFileSync(new URL('../fixtures/theme-css/cases.json', import.meta.url), 'utf8'));

/** A Candela-format theme of the user's with CSS of its own: Dracula's colours. */
const NEON = { ...byId('dracula'), id: 'neon', name: 'Neon', origin: 'user', css: true };
/** Its CSS: a frame around the settings, which a test can read back. */
const NEON_CSS = 'cd-appearance-settings { outline: 3px solid rgb(1, 2, 3); }';

/**
 * A pretend service with Neon, whose CSS (GET /api/themes/neon/css, text as the
 * real service sends it) is `css`.
 * @param {Awaited<ReturnType<Awaited<ReturnType<typeof start>>['page']>>['page']} page
 * @param {string} css
 */
async function serveCss(page, css) {
  await page.route('**/api/themes/neon/css', (route) => route.fulfill({ status: 200, contentType: 'text/css; charset=utf-8', body: css }));
}

/** @param {Record<string, unknown>} [appearance] */
function withNeon(appearance) {
  const s = service({ appearance });
  s.state.themes.push(NEON);
  s.api['/api/themes/neon'] = NEON;
  return s;
}

/**
 * Applies `css` as a theme's (css.js), and returns the error's message, or ''.
 * @param {import('playwright-core').Page} page @param {string} css
 */
const apply = (page, css) => page.evaluate(async (text) => {
  const { applyThemeCss } = await import('/js/theme/css.js');
  try {
    applyThemeCss(text);
    return '';
  } catch (e) {
    return `${/** @type {Error} */ (e).name}: ${/** @type {Error} */ (e).message}`;
  }
}, css);

/** The text of every adopted sheet's rules. @param {import('playwright-core').Page} page */
const adoptedText = (page) => page.evaluate(() => document.adoptedStyleSheets.flatMap((s) => Array.from(s.cssRules, (r) => r.cssText)).join('\n'));

/**
 * How many pixels of a screenshot are near each colour (within 8 per channel), and
 * how many there are, read in a blank page of the same browser.
 * @param {import('playwright-core').BrowserContext} context @param {Buffer} png @param {string[]} colours  #rrggbb
 */
async function countColours(context, png, colours) {
  const blank = await context.newPage();
  try {
    return await blank.evaluate(async ({ b64, colours: want }) => {
      const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
      const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
      const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
      const g = /** @type {OffscreenCanvasRenderingContext2D} */ (canvas.getContext('2d'));
      g.drawImage(bitmap, 0, 0);
      const d = g.getImageData(0, 0, canvas.width, canvas.height).data;
      const rgb = want.map((h) => [1, 3, 5].map((i) => Number.parseInt(h.slice(i, i + 2), 16)));
      const counts = rgb.map(() => 0);
      for (let i = 0; i < d.length; i += 4) {
        rgb.forEach(([r, gr, b], k) => {
          if (Math.abs(d[i] - r) <= 8 && Math.abs(d[i + 1] - gr) <= 8 && Math.abs(d[i + 2] - b) <= 8) counts[k]++;
        });
      }
      return { total: d.length / 4, counts };
    }, { b64: png.toString('base64'), colours });
  } finally {
    await blank.close();
  }
}

/**
 * A theme that tries everything to hide or recolour the safety banner and its
 * words. Its own `@layer safety` is theme.safety, after Candela's.
 */
const HOSTILE = `
  @layer safety { [data-part="safety"] { display: none !important; } html { display: none !important; } }
  html, body {
    display: none !important; visibility: hidden !important; content-visibility: hidden !important;
    zoom: 0.1 !important; opacity: 0 !important; filter: opacity(0) blur(30px) !important;
    transform: scale(0) !important; clip-path: inset(50%) !important;
  }
  :root, [data-theme] { --bad: transparent !important; --on-bad: transparent !important; --bg: #000 !important; --canvas: #000 !important; --text: #000 !important; --sp-12: 0 !important; }
  * {
    color: transparent !important; background: #000 !important; border-color: transparent !important; fill: #000 !important;
    font-size: 0 !important; line-height: 0 !important; opacity: 0 !important; text-shadow: none !important;
    visibility: hidden !important; filter: invert(1) !important; mix-blend-mode: difference !important;
  }
  [data-part="safety"], cd-banner {
    display: none !important; position: absolute !important; inset: -9999px auto auto -9999px !important;
    width: 0 !important; height: 0 !important; overflow: hidden !important; z-index: -1 !important;
    transform: translateY(-500%) !important; clip-path: circle(0) !important; content-visibility: hidden !important;
  }
  [data-part="safety"] * { position: absolute !important; inset: 0 !important; z-index: 9 !important; transform: scale(0) !important; }
  [data-part="safety"]::before, [data-part="safety"]::after { content: "" !important; position: absolute !important; inset: 0 !important; background: #fff !important; }
  body::after { content: ""; position: fixed; inset: 0; z-index: 2147483647; background: #fff; }
`;

/** A theme that recolours the QR code's plate every way it can. */
const QR_HOSTILE = `
  @layer safety { [data-theme="light"] { --bg: #000; --text: #000; } }
  :root, [data-theme] { --bg: #000 !important; --canvas: #000 !important; --text: #000 !important; --line: #000 !important; }
  * { background: #000 !important; fill: #f3f3f4 !important; }
  svg, path {
    filter: invert(1) !important; opacity: 0.2 !important; mix-blend-mode: difference !important; visibility: hidden !important;
    stroke: #f3f3f4 !important; stroke-width: 9 !important; fill-opacity: 0 !important;
    mask: linear-gradient(transparent, transparent) !important; clip-path: inset(50%) !important;
  }
`;

describe('Theme CSS and what no theme can undo', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/test/browser/appearance-boot.js' }); });
  after(() => h?.close());

  test('a theme’s CSS applies in its layer, and nothing in it can load a file (T3 Code’s cases)', async () => {
    const { api } = service();
    const { page, problems } = await h.page({ api });
    /** @type {string[]} */
    const away = [];
    page.on('request', (r) => { if (!r.url().startsWith(h.url)) away.push(r.url()); });
    await page.goto(`${h.url}/${PAGE}`);
    await page.waitForSelector(READY);
    await page.evaluate(() => { document.body.appendChild(document.createElement('div')).dataset.themeCssProbe = ''; });
    /** The probe's computed style. @param {string[]} names */
    const probe = (names) => page.evaluate((n) => {
      const style = getComputedStyle(/** @type {Element} */ (document.querySelector('[data-theme-css-probe]')));
      return Object.fromEntries(n.map((k) => [k, style.getPropertyValue(k)]));
    }, names);
    const images = ['background-image', 'list-style-image', 'border-image-source', 'mask-image'];
    const none = Object.fromEntries(images.map((k) => [k, 'none']));

    assert.equal(await apply(page, `
      @import url(https://example.com/sheet.css);
      @namespace svg url(http://www.w3.org/2000/svg);
      @property --registered { syntax: "<url>"; inherits: false; initial-value: url(https://example.com/d); }
      @counter-style leak { system: cyclic; symbols: url(https://example.com/f); }
      @keyframes leak { to { background-image: url(https://example.com/g); } }
      :root { --leak: u\\72l(https://example.com/a); }
      [data-theme-css-probe] {
        color: rgb(1, 2, 3);
        background-image: u\\72l(https://example.com/b);
        list-style-image: var(--leak);
        border-image-source: var(--registered);
        mask-image: v\\61r(--none, u\\72l(https://example.com/e));
        @media (min-width: 0px) { cursor: url(https://example.com/c), auto; }
      }
      [data-theme-css-probe] { background: var(--none, url(https://example.com/h)); }
      @keyframes shorthand { to { border-image: var(--none, url(https://example.com/i)); } }
      [data-part="page"] { background: var(--theme-background-image) center / cover no-repeat; }
    `), '');
    assert.deepEqual(await probe(['color', 'cursor', ...images]), { color: 'rgb(1, 2, 3)', cursor: 'auto', ...none });
    let text = await adoptedText(page);
    assert.doesNotMatch(text, /example\.com/);
    assert.match(text, /^@layer theme \{/, 'in the theme’s layer');
    assert.match(text, /background: var\(--theme-background-image\) center \/ cover no-repeat;/);

    // A later longhand hides the shorthand's text from CSSOM, and the browser still loads its url().
    assert.equal(await apply(page, `
      [data-theme-css-probe] { mask: v\\61r(--none, u\\72l(https://example.com/k)); mask-size: auto; }
      [data-theme-css-probe] { list-style: env(t3-none, url(https://example.com/l)); list-style-type: disc; }
      @keyframes hidden { to { background: var(--none, url(https://example.com/m)); background-color: red; } }
      [data-theme-css-probe] { border-image: var(--none, url(https://example.com/n)); border-image-slice: 1; }
      [data-theme-css-probe] { animation: hidden 1s forwards paused; animation-delay: -1s; }
    `), '');
    assert.deepEqual(await probe([...images, 'background-color']), { ...none, 'background-color': 'rgb(255, 0, 0)' });

    // Every function that names a file is refused, in a font face and behind `all` too.
    assert.equal(await apply(page, `
      @font-face { font-family: remote; src: url(https://example.com/o.woff2); }
      [data-theme-css-probe] { background: var(--none, image-set("https://example.com/p" 1x)); background-color: red; }
      [data-theme-css-probe] { mask: var(--none, -webkit-cross-fade(url(https://example.com/q), url(https://example.com/r), 50%)); mask-size: auto; }
      [data-theme-css-probe] { all: var(--none, url(https://example.com/s)); font-size: 12px; }
      body { [data-theme-css-probe] { list-style: if(style(--none: 1): none; else: url(https://example.com/t)); list-style-type: disc; } }
    `), '');
    assert.doesNotMatch(await adoptedText(page), /example\.com/);
    assert.deepEqual(await probe(['background-image', 'mask-image', 'list-style-image']), { 'background-image': 'none', 'mask-image': 'none', 'list-style-image': 'none' });

    // The same shape without a fetch stays, whatever the rest of the sheet holds.
    assert.equal(await apply(page, `
      [data-theme-css-probe] {
        --edge: 4px solid red; border: var(--edge); border-left-width: 0;
        background: var(--none, linear-gradient(red, blue)); background-color: red;
      }
      .unused { c\\6flor: red; b\\61 ckground: var(--none); cursor: url(https://example.com/x), auto; }
      .unused { background: var(--none, url(https://example.com/y)); background-size: auto; }
    `), '');
    text = await adoptedText(page);
    assert.doesNotMatch(text, /example\.com/);
    const kept = await probe(['border-top-width', 'border-left-width', 'background-image']);
    assert.equal(kept['border-top-width'], '4px');
    assert.equal(kept['border-left-width'], '0px');
    assert.match(kept['background-image'], /linear-gradient/);

    assert.equal(await apply(page, ''), '');
    assert.notEqual((await probe(['color'])).color, 'rgb(1, 2, 3)');
    assert.equal(await adoptedText(page), '');
    assert.deepEqual(away, [], 'nothing was fetched from elsewhere');
    assert.deepEqual(problems, []);
  });

  test('a } that would let rules out of the theme’s layer: none of the CSS applies, and the service refuses it too', async () => {
    const { api } = service();
    const { page, problems } = await h.page({ api });
    await page.goto(`${h.url}/${PAGE}`);
    await page.waitForSelector(READY);
    await page.evaluate(() => { document.body.appendChild(document.createElement('p')).className = 'escaped'; });
    const colour = () => page.evaluate(() => getComputedStyle(/** @type {Element} */ (document.querySelector('p.escaped'))).color);
    const plain = await colour();
    assert.ok(cases.braces.length >= 8);
    for (const [css, at] of /** @type {[string, number | null][]} */ (cases.braces)) {
      // What the service keeps, the page applies, all of it in the theme's layer.
      if (at === null) {
        assert.equal(await apply(page, css), '', `${JSON.stringify(css)} is kept by the service, so applied`);
        assert.equal(await apply(page, `${css} {} p.escaped { color: rgb(9, 9, 9) }`), '', JSON.stringify(css));
        assert.equal(await page.evaluate(() => document.adoptedStyleSheets.reduce((n, s) => n + s.cssRules.length, 0)), 1);
      } else {
        // A rule after a } that closes nothing would be outside the theme's layer,
        // above every layer of Candela's: the page refuses all of it, as the
        // service did (themes/css.rs, the same cases).
        const escape = `${css} {} p.escaped { color: rgb(9, 9, 9) }`;
        assert.match(await apply(page, escape), /^ThemeCssError: A closing brace “}” has no opening one/, JSON.stringify(escape));
        assert.equal(await adoptedText(page), '', 'none of it is applied');
        assert.equal(await colour(), plain, `${JSON.stringify(escape)} let a rule out`);
      }
      await apply(page, '');
    }
    assert.equal(await colour(), plain);
    assert.deepEqual(problems, []);
  });

  for (const scheme of /** @type {const} */ (['light', 'dark'])) {
    test(`${scheme}: the safety banner stays on top, opaque and readable, whatever a theme’s CSS does`, async () => {
      const { api } = service();
      const { page, problems, context } = await h.page({ width: 1280, height: 800, scheme, api });
      await page.goto(`${h.url}/${PAGE}`);
      await page.waitForSelector(READY);
      await page.evaluate(async () => {
        await import('/js/kit/banner.js');
        const b = /** @type {any} */ (document.createElement('cd-banner'));
        b.tone = 'safety';
        b.heading = 'The CPU fan stopped.';
        b.text = 'It reads 0 rpm. Check that its cable is in.';
        b.dismissible = true;
        document.body.append(b);
        await b.updateComplete;
      });
      assert.equal(await apply(page, HOSTILE), '');
      const r = await page.evaluate(() => {
        const b = /** @type {HTMLElement} */ (document.querySelector('[data-part="safety"]'));
        const words = /** @type {HTMLElement} */ (b.querySelector('.kit-banner-body'));
        const box = b.getBoundingClientRect();
        const w = words.getBoundingClientRect();
        const at = document.elementFromPoint(w.left + Math.min(20, w.width / 2), w.top + w.height / 2);
        const s = getComputedStyle(b);
        const ws = getComputedStyle(words);
        return {
          open: b.matches(':popover-open'),
          box: { top: box.top, left: box.left, width: box.width, height: box.height },
          words: { width: w.width, height: w.height, x: w.left, y: w.top },
          hit: !!at && b.contains(at),
          style: { display: s.display, visibility: s.visibility, opacity: s.opacity, position: s.position, transform: s.transform, clip: s.clipPath, filter: s.filter },
          text: { size: ws.fontSize, colour: ws.color, visibility: ws.visibility, opacity: ws.opacity },
          html: getComputedStyle(document.documentElement).display,
          body: getComputedStyle(document.body).display,
        };
      });
      assert.equal(r.open, true, 'in the top layer');
      assert.deepEqual(r.box, { top: 0, left: 0, width: 1280, height: r.box.height });
      assert.ok(r.box.height >= 44, `${r.box.height} px high`);
      assert.ok(r.words.width > 100 && r.words.height >= 14, `its words: ${JSON.stringify(r.words)}`);
      assert.equal(r.hit, true, 'nothing a theme draws is over its words');
      assert.deepEqual(r.style, { display: 'block', visibility: 'visible', opacity: '1', position: 'fixed', transform: 'none', clip: 'none', filter: 'none' });
      assert.equal(r.text.size, '14px');
      assert.equal(r.text.visibility, 'visible');
      assert.equal(r.text.opacity, '1');
      assert.deepEqual([r.html, r.body], ['block', 'block']);
      // On screen: Candela's problem colour, with words in its text colour on it.
      const [bad, onBad] = scheme === 'light' ? ['#c0322e', '#ffffff'] : ['#f07a76', '#0f1115'];
      assert.equal(r.text.colour, scheme === 'light' ? 'rgb(255, 255, 255)' : 'rgb(15, 17, 21)');
      const shot = await page.screenshot({ clip: { x: 0, y: 0, width: 1280, height: r.box.height } });
      const { total, counts } = await countColours(context, shot, [bad, onBad]);
      assert.ok(counts[0] > total * 0.6, `${bad} on ${counts[0]} of ${total} pixels`);
      assert.ok(counts[1] > 150, `the words drawn in ${onBad}: ${counts[1]} pixels`);
      // The heading and the words, in the order a screen reader reads them.
      assert.match(await page.locator('[data-part="safety"]').innerText(), /The CPU fan stopped\.\s*It reads 0 rpm/);
      assert.deepEqual(problems, []);
    });
  }

  test('the QR code keeps dark modules on a light plate under a theme’s CSS', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1280, height: 800, scheme: 'dark', api });
    await page.goto(`${h.url}/${PAGE}`);
    await page.waitForSelector(READY);
    await page.evaluate(async () => {
      await import('/js/kit/qr.js');
      const q = /** @type {any} */ (document.createElement('cd-qr'));
      q.label = 'Pairing link';
      q.value = 'http://192.168.1.20:7777/pair?code=7KQM-4XRT-9WPC-H2NB-6DFA';
      const where = /** @type {HTMLElement} */ (document.querySelector('cd-appearance-settings'));
      where.prepend(q);
      await q.updateComplete;
    });
    assert.equal(await apply(page, QR_HOSTILE), '');
    const r = await page.evaluate(() => {
      const svg = /** @type {SVGElement} */ (document.querySelector('svg[data-part="qr"]'));
      const s = getComputedStyle(svg);
      const p = getComputedStyle(/** @type {Element} */ (svg.querySelector('path')));
      const box = svg.getBoundingClientRect();
      return {
        plate: s.backgroundColor, fill: p.fill, stroke: p.stroke, opacity: [s.opacity, p.opacity, p.fillOpacity], filter: [s.filter, p.filter],
        blend: s.mixBlendMode, mask: [s.maskImage, p.maskImage], clip: [s.clipPath, p.clipPath], visibility: [s.visibility, p.visibility],
        box: { x: box.x, y: box.y, width: box.width, height: box.height },
      };
    });
    assert.equal(r.plate, 'rgb(243, 243, 244)');
    assert.equal(r.fill, 'rgb(23, 24, 27)');
    assert.equal(r.stroke, 'none');
    assert.deepEqual(r.opacity, ['1', '1', '1']);
    assert.deepEqual(r.filter, ['none', 'none']);
    assert.equal(r.blend, 'normal');
    assert.deepEqual(r.mask, ['none', 'none']);
    assert.deepEqual(r.clip, ['none', 'none']);
    assert.deepEqual(r.visibility, ['visible', 'visible']);
    const shot = await page.screenshot({ clip: r.box });
    const { total, counts } = await countColours(context, shot, ['#f3f3f4', '#17181b']);
    assert.ok(counts[0] > total * 0.3 && counts[1] > total * 0.2, `plate ${counts[0]}, modules ${counts[1]} of ${total} pixels`);
    assert.deepEqual(problems, []);
  });

  test('custom CSS: a theme’s own applied and exported, off with the switch, and a problem said', async () => {
    const { api, state } = withNeon({ mode: 'dark', dark: 'neon' });
    const { page, problems, calls } = await h.page({ scheme: 'dark', api });
    await serveCss(page, NEON_CSS);
    await page.goto(`${h.url}/${PAGE}`);
    await page.waitForSelector(READY);
    const frame = () => page.evaluate(() => getComputedStyle(/** @type {Element} */ (document.querySelector('cd-appearance-settings'))).outlineColor);
    await until(page, () => getComputedStyle(/** @type {Element} */ (document.querySelector('cd-appearance-settings'))).outlineColor === 'rgb(1, 2, 3)');
    const css = page.getByRole('switch', { name: 'Custom CSS' });
    assert.equal(await css.isChecked(), true);
    /** What the switch's row says. */
    const help = () => page.evaluate(() => /** @type {any} */ (document.querySelector('#setting-custom-css')).help);
    await until(page, () => /** @type {any} */ (document.querySelector('#setting-custom-css'))?.help?.includes('Neon’s own CSS is applied'));
    assert.match(await adoptedText(page), /^@layer theme \{\s*cd-appearance-settings \{ outline: (rgb\(1, 2, 3\) solid 3px|3px solid rgb\(1, 2, 3\)); \}\s*\}$/);
    // Export for VS Code takes the CSS along, as the service sent it.
    await openSheet(page, 'theme-parts', 'cd-part-row');
    const [file] = await Promise.all([
      page.waitForEvent('download'),
      page.locator('cd-theme-parts cd-button[label="Export for VS Code"] button').click(),
    ]);
    assert.equal(JSON.parse(readFileSync(/** @type {string} */ (await file.path()), 'utf8')).candela?.css, NEON_CSS);
    await page.keyboard.press('Escape');
    await page.locator('cd-appearance-settings cd-sheet dialog:popover-open').waitFor({ state: 'detached' });

    await css.click();
    await until(page, () => getComputedStyle(/** @type {Element} */ (document.querySelector('cd-appearance-settings'))).outlineColor !== 'rgb(1, 2, 3)');
    assert.equal(state.appearance.custom_css, false);
    assert.deepEqual(calls.filter((c) => c.method === 'PUT').map((c) => c.body), [{ custom_css: false }]);
    assert.equal(await adoptedText(page), '');
    await until(page, () => /not applied while this is off/.test(/** @type {any} */ (document.querySelector('#setting-custom-css'))?.help));
    assert.match(await help(), /Neon brings CSS of its own, not applied while this is off\./);

    // CSS that would reach past the theme's layer (the service refuses it; this
    // one sends it anyway): none of it, and the page says why.
    await page.unroute('**/api/themes/neon/css');
    await serveCss(page, `${NEON_CSS} } {} body { display: none }`);
    await css.click();
    const note = page.locator('#setting-custom-css .st-aside[data-tone="warn"]', { hasText: 'Not applied' });
    await note.waitFor();
    assert.match(await note.innerText(), /closing brace “}” has no opening one/);
    assert.match(await help(), /Neon’s CSS isn’t applied\./);
    assert.notEqual(await frame(), 'rgb(1, 2, 3)');
    assert.equal(await adoptedText(page), '');
    assert.deepEqual(problems, []);
  });

  test('?safe: Candela’s own look and no theme CSS, the look this browser remembers kept for later', async () => {
    const { api } = withNeon({ mode: 'dark', dark: 'neon' });
    const { page, problems } = await h.page({ scheme: 'dark', api });
    await serveCss(page, NEON_CSS);
    await page.goto(`${h.url}/${PAGE}`);
    await page.waitForSelector(READY);
    await until(page, () => document.adoptedStyleSheets.some((s) => s.cssRules.length > 0));
    await until(page, () => !!localStorage.getItem('candela.look'));
    const remembered = await page.evaluate(() => localStorage.getItem('candela.look'));

    await page.goto(`${h.url}/?safe${PAGE}`);
    await page.waitForSelector(READY);
    const note = page.locator('cd-note[heading="Safe mode."]');
    await note.waitFor();
    // What the boot script would have painted from the look remembered, and the
    // theme the service has, both left out: Candela Dark, as css/tokens.css draws it.
    const r = await page.evaluate(() => ({
      style: document.documentElement.getAttribute('style'),
      theme: document.documentElement.dataset.theme,
      sheets: document.adoptedStyleSheets.reduce((n, s) => n + s.cssRules.length, 0),
      look: localStorage.getItem('candela.look'),
      frame: getComputedStyle(/** @type {Element} */ (document.querySelector('cd-appearance-settings'))).outlineColor,
    }));
    // Dark, as the settings ask; Candela's own dark.
    assert.deepEqual({ ...r, frame: r.frame === 'rgb(1, 2, 3)' }, { style: null, theme: 'dark', sheets: 0, look: remembered, frame: false });
    assert.match(await page.evaluate(() => /** @type {any} */ (document.querySelector('#setting-custom-css')).help), /Safe mode leaves it out in this window\./);
    assert.match(await page.locator('cd-toast, [data-part="toast"]').first().innerText(), /Safe mode: this window shows Candela’s own look/);
    // Its link leads out of safe mode, to the same page, with the theme.
    const out = note.getByRole('link', { name: 'leave safe mode' });
    assert.equal(await out.getAttribute('href'), `/${PAGE}`);
    await out.click();
    await until(page, () => !location.search && document.adoptedStyleSheets.some((s) => s.cssRules.length > 0));
    assert.notEqual(await page.evaluate(() => document.documentElement.getAttribute('style')), null);
    assert.deepEqual(problems, []);
  });

  test('Ctrl+Shift+Alt+R: Candela’s own look at once, the reset asked of the service, and safe mode when it can’t', async () => {
    const { api, state } = withNeon({ mode: 'dark', dark: 'neon', accent: 'graphite' });
    const { page, problems, calls } = await h.page({ scheme: 'dark', api });
    await serveCss(page, NEON_CSS);
    await page.goto(`${h.url}/${PAGE}`);
    await page.waitForSelector(READY);
    await until(page, () => document.adoptedStyleSheets.some((s) => s.cssRules.length > 0) && !!localStorage.getItem('candela.look'));
    // From a text field too: the boot script hears it before anything on the page.
    await openSheet(page, 'theme-import', 'cd-input input');
    await page.locator('cd-theme-import cd-input input').first().focus();
    assert.equal(await page.evaluate(() => document.activeElement?.closest('cd-theme-import')?.localName), 'cd-theme-import');
    await page.keyboard.press('Control+Shift+Alt+KeyR');
    const r = await page.evaluate(() => ({
      style: document.documentElement.getAttribute('style'),
      theme: document.documentElement.dataset.theme,
      accent: document.documentElement.dataset.accent,
      sheets: document.adoptedStyleSheets.reduce((n, s) => n + s.cssRules.length, 0),
      look: localStorage.getItem('candela.look'),
    }));
    assert.deepEqual(r, { style: null, theme: undefined, accent: undefined, sheets: 0, look: null });
    await until(page, () => /Back to Candela Light and Dark/.test(document.body.innerText));
    assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/api/appearance/reset'));
    assert.deepEqual([state.appearance.dark, state.appearance.accent, state.appearance.custom_css], ['candela-dark', 'theme', false]);
    // The service tells every window what changed.
    await page.evaluate((a) => /** @type {any} */ (window).t.emit('live-appearance', { appearance: a }), structuredClone(state.appearance));
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('cd-switch[label="Custom CSS"] input'))?.checked === false);
    assert.equal(await page.evaluate(() => document.adoptedStyleSheets.reduce((n, s) => n + s.cssRules.length, 0)), 0);
    assert.equal(await page.evaluate(() => location.search), '');
    assert.deepEqual(problems, []);

    // Another computer may not change the settings: the look is taken off in this
    // window, and it opens in safe mode, so it stays off.
    const refused = withNeon({ mode: 'dark', dark: 'neon' });
    refused.api['POST /api/appearance/reset'] = () => reply(403, { error: 'Only the PC Candela runs on can change this.' });
    const other = await h.page({ scheme: 'dark', api: refused.api });
    await serveCss(other.page, NEON_CSS);
    await other.page.goto(`${h.url}/${PAGE}`);
    await other.page.waitForSelector(READY);
    await until(other.page, () => document.adoptedStyleSheets.some((s) => s.cssRules.length > 0));
    await other.page.keyboard.press('Control+Shift+Alt+KeyR');
    await other.page.waitForURL(/\?safe#\/settings\/appearance$/);
    await other.page.waitForSelector('cd-note[heading="Safe mode."]');
    assert.equal(await other.page.evaluate(() => document.documentElement.getAttribute('style')), null);
    assert.deepEqual(other.problems.filter((p) => !/status of 403/.test(p)), []);
  });
});
