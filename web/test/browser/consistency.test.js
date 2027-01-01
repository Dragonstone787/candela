// One frame for every page (docs/develop/website-kit.md, "Layout"): at each width,
// every route has its title at the same place, the page area at the same left
// edge with the same gutters, the page as wide as that area (no page sets a
// width of its own), and its content starting at that left edge. Only the
// window's width changes what is wide: the numbers are the frame's
// (docs/develop/website-frame.md, "The frame"). A page whose template places it otherwise is named in
// EXCEPT, with why.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

/** Every page's route, and the router's name of the page it shows. */
const ROUTES = /** @type {const} */ ([
  ['#/home', 'home'], ['#/devices', 'devices'], ['#/lighting', 'lighting'], ['#/lighting/layout', 'lighting'],
  ['#/cooling', 'cooling'], ['#/performance', 'performance'], ['#/osd', 'osd'], ['#/monitor', 'monitor'], ['#/monitor/calculated', 'monitor'],
  ['#/monitor/alerts', 'monitor'], ['#/audio', 'audio'], ['#/keyboard', 'keyboard'], ['#/keyboard/keys', 'keyboard'], ['#/keyboard/layouts', 'keyboard'], ['#/keyboard/games', 'keyboard'], ['#/games', 'games'],
  ['#/profiles', 'profiles'], ['#/modules', 'modules'], ['#/modules/extensions/capture', 'capture'],
  ['#/settings', 'settings'], ['#/settings/general', 'settings'], ['#/settings/appearance', 'settings'], ['#/settings/pc', 'settings'], ['#/settings/connections', 'settings'], ['#/settings/updates', 'settings'], ['#/settings/expert', 'settings'], ['#/kit', 'kit'],
]);

/**
 * The frame at each width (plan, 5.1): the navigation's width (none on a phone)
 * and the gutter; the page area is the rest. 900 (the rail): 768 px, 1280: 976 px, 1920: 1616, 5120:
 * 4816 (plan, 4.4).
 */
const FRAME = /** @type {Record<number, { nav: number, gutter: number }>} */ ({
  390: { nav: 0, gutter: 16 },
  900: { nav: 84, gutter: 24 },
  1280: { nav: 240, gutter: 32 },
  1920: { nav: 240, gutter: 32 },
  2560: { nav: 240, gutter: 32 },
  5120: { nav: 240, gutter: 32 },
});

/** Routes whose template places them otherwise (plan, 5.3), with why. @type {Record<string, string>} */
const EXCEPT = ({
  '#/lighting': 'the canvas (plan, 8.3): the stage runs edge to edge under the header, through the gutters',
  '#/lighting/layout': 'the canvas in Arrange, the same frame',
  '#/monitor/alerts': 'the alerts open in a sheet over the page (plan, 8.6): the sheet runs from the window’s edge on a phone',
});

describe('one frame for every page', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  for (const width of Object.keys(FRAME).map(Number)) {
    test(`${width} px: every route has its title, its left edge and its gutters at the same place`, async () => {
      const { page, problems, context } = await h.page({ width, height: 1000, api: pretend() });
      await liveService(page);
      await page.goto(`${h.url}/#/home`);
      await shows(page, 'home');
      const { nav, gutter } = FRAME[width];
      const left = nav + gutter;
      const right = width - gutter;
      /** @type {Record<string, string>} */
      const title = {};
      for (const [hash, name] of ROUTES) {
        await page.evaluate((x) => { location.hash = x; }, hash);
        await shows(page, name);
        const m = await page.evaluate(() => {
          const r = (/** @type {Element} */ el) => el.getBoundingClientRect();
          const main = /** @type {HTMLElement} */ (document.getElementById('main'));
          const ms = getComputedStyle(main);
          const pg = /** @type {HTMLElement} */ (main.querySelector(':scope > .page:not([hidden])'));
          const header = /** @type {HTMLElement} */ (document.querySelector('cd-page-header'));
          const h1 = /** @type {HTMLElement} */ (header.querySelector('[data-part="page-title"]'));
          // On a phone the top bar shows the title; the header keeps it for screen readers.
          const phone = document.querySelector('cd-app')?.getAttribute('data-layout') === 'phone';
          const shownTitle = phone ? /** @type {HTMLElement} */ (document.querySelector('cd-top-bar .shell-top-title')) : h1;
          // The part of the width an element's scrolling or clipping boxes show (a
          // strip of tabs scrolled to the one chosen hides the first ones).
          /** @type {Map<Element, [number, number]>} */
          const clips = new Map();
          /** @param {Element | null} el @returns {[number, number]} */
          const shownBy = (el) => {
            if (!el || el === pg) return [-Infinity, Infinity];
            const known = clips.get(el);
            if (known) return known;
            const [l, rr] = shownBy(el.parentElement);
            const own = getComputedStyle(el).overflowX !== 'visible' ? r(el) : null;
            /** @type {[number, number]} */
            const c = own ? [Math.max(l, own.left), Math.min(rr, own.right)] : [l, rr];
            clips.set(el, c);
            return c;
          };
          // The page's content: the leftmost of what it shows (boxes with a size, in the flow).
          // A box that paints nothing of its own (no background, border or shadow)
          // shows only what is in it, so it counts from inside its padding: a list
          // with room for its focus rings (Settings' categories: 2 px of padding,
          // drawn back by as much margin) shows nothing in that room.
          let contentLeft = Infinity;
          for (const el of pg.querySelectorAll('*')) {
            const b = r(el);
            if (b.width < 1 || b.height < 1) continue;
            const cs = getComputedStyle(el);
            if (cs.position === 'fixed' || cs.position === 'absolute') continue;
            const paints = cs.backgroundImage !== 'none' || !/^(transparent|rgba\(.*,\s*0\))$/.test(cs.backgroundColor)
              || (cs.borderLeftStyle !== 'none' && parseFloat(cs.borderLeftWidth) > 0) || cs.boxShadow !== 'none'
              || el.matches('img, svg, canvas, video, iframe, input, select, textarea');
            const inset = paints ? 0 : parseFloat(cs.borderLeftWidth) + parseFloat(cs.paddingLeft);
            const [cl, cr] = shownBy(el.parentElement);
            const left = Math.max(b.left + inset, cl);
            if (Math.min(b.right, cr) - left < 1) continue;
            contentLeft = Math.min(contentLeft, left);
          }
          return {
            main: [r(main).left + parseFloat(ms.paddingLeft), r(main).right - parseFloat(ms.paddingRight)].map(Math.round),
            page: [r(pg).left, r(pg).right].map(Math.round),
            header: Math.round(r(header).left + parseFloat(getComputedStyle(header).paddingLeft)),
            title: [r(shownTitle).left, r(shownTitle).top].map(Math.round),
            // Where the header starts on the page (under the top bar on a phone, whatever the page's
            // height), however far the page is scrolled: `#/monitor/calculated` scrolls to its card.
            head: Math.round(r(header).top + window.scrollY),
            content: Math.round(contentLeft),
            over: document.documentElement.scrollWidth - window.innerWidth,
          };
        });
        title[hash] = [...m.title, m.head].join(',');
        if (EXCEPT[hash]) continue;
        assert.deepEqual(m.main, [left, right], `${hash}: the page area runs from ${left} to ${right}`);
        assert.deepEqual(m.page, [left, right], `${hash}: the page is as wide as the page area`);
        assert.equal(m.header, left, `${hash}: the header starts at the page’s left edge`);
        assert.equal(m.content, left, `${hash}: the content starts at the left edge`);
        assert.ok(m.over <= 0, `${hash}: ${m.over} px wider than the window`);
      }
      // The title, and the header it is in, at one place on every route.
      const places = new Set(Object.entries(title).filter(([hash]) => !EXCEPT[hash]).map(([, at]) => at));
      assert.equal(places.size, 1, `the title at one place: ${JSON.stringify(title)}`);
      assert.deepEqual(real(problems), []);
      await context.close();
    });
  }
});

/**
 * One rule for every page's header (docs/develop/website-frame.md, "The page's header"): the
 * title alone (no suffix such as "Default profile"), at most one line under it,
 * the page's sections as tabs in the header, and no second intro in the page;
 * every tab of a page shows the same header. Each group is a page and its tabs,
 * with the title its navigation item has.
 */
const HEADER_PAGES = /** @type {const} */ ([
  ['Home', 'home', ['#/home']],
  // One canvas in two modes: the switch is the canvas's own, at its toolbar's start (no tabs in the header).
  ['Lighting', 'lighting', ['#/lighting', '#/lighting/layout']],
  // One overview: its side panels open from the header's buttons (no tabs).
  ['Audio', 'audio', ['#/audio']],
  ['Keybinds', 'keyboard', ['#/keyboard', '#/keyboard/keys', '#/keyboard/layouts', '#/keyboard/games']],
  ['Games', 'games', ['#/games']],
  // One overview: a brand and a module open in a side sheet (no tabs).
  ['Modules', 'modules', ['#/modules']],
]);

describe('one header rule for every page', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('the title alone, at most one line under it, the sections as tabs in the header, the same on every tab, no second intro', async () => {
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api: pretend() });
    await liveService(page);
    await page.goto(`${h.url}/#/home`);
    await shows(page, 'home');
    for (const [title, name, hashes] of HEADER_PAGES) {
      /** @type {string[]} */
      const seen = [];
      for (const hash of hashes) {
        await page.evaluate((x) => { location.hash = x; }, hash);
        await shows(page, name);
        await page.waitForTimeout(150);
        const head = await page.evaluate(() => {
          const header = /** @type {HTMLElement} */ (document.querySelector('cd-page-header'));
          const h1 = /** @type {HTMLElement} */ (header.querySelector('[data-part="page-title"]'));
          const shown = (/** @type {Element} */ el) => !el.closest('[hidden]') && el.getBoundingClientRect().height > 0;
          const text = h1.querySelector('.shell-title-text')?.textContent ?? '';
          return {
            title: text.trim(),
            more: (h1.textContent ?? '').replace(text, '').trim(),
            lines: [...header.querySelectorAll('.shell-description')].filter(shown).map((p) => p.textContent?.trim() ?? ''),
            tabs: [...header.querySelectorAll('[data-part="tabs"] a')].map((a) => a.textContent?.trim() ?? ''),
            intros: [...document.querySelectorAll('#main > .page:not([hidden]) .tab-tools-text')].filter(shown).map((p) => p.textContent?.trim() ?? '').filter(Boolean),
          };
        });
        assert.equal(head.title, title, `${hash}: the title is the page’s name`);
        assert.equal(head.more, '', `${hash}: nothing after the title`);
        assert.ok(head.lines.length <= 1, `${hash}: at most one line under the title: ${JSON.stringify(head.lines)}`);
        assert.ok(head.lines.every((l) => !/\.\s+\S/.test(l)), `${hash}: the line is one sentence: ${head.lines}`);
        assert.deepEqual(head.intros, [], `${hash}: no second intro in the page`);
        if (hashes.length > 1 && name !== 'lighting') assert.equal(head.tabs.length, hashes.length, `${hash}: its sections are tabs in the header: ${head.tabs}`);
        // A tab's count is live data (Modules' "Installed (3)"); its name is the header's.
        seen.push(JSON.stringify([head.title, head.lines, head.tabs.map((t) => t.replace(/\s*\(\d+\)$/, ''))]));
      }
      assert.equal(new Set(seen).size, 1, `${title}: every tab shows the same header: ${seen.join(' | ')}`);
    }
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
