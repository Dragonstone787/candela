// Jobs and pairing (kit/progress.js, kit/steps.js, kit/qr.js) on the kit page in
// a browser: what screen readers get from a progress bar, an install's steps
// and a QR code; a failed step; the steps in a row, or one under the other on
// a phone; and a QR code on a light plate in both themes, each module a whole
// number of pixels.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';

const skip = await skipReason();

/** The light and dark panes of the kit page. */
const L = 'cd-section[data-theme="light"]';
const D = 'cd-section[data-theme="dark"]';

/**
 * What screen readers get, from the browser's accessibility tree: the nodes
 * with one of `roles` in the light pane, in its order, with their name,
 * description, value and properties, and the texts inside them.
 * @param {import('playwright-core').Page} page @param {string[]} roles
 */
async function heard(page, roles) {
  const cdp = await page.context().newCDPSession(page);
  const { nodes } = await cdp.send('Accessibility.getFullAXTree');
  // The light pane's nodes with those roles; each sample shows in both panes.
  const { result } = await cdp.send('Runtime.evaluate', { expression: `document.querySelector('${L}')` });
  const inPane = new Set();
  for (const role of roles) {
    for (const n of (await cdp.send('Accessibility.queryAXTree', { objectId: result.objectId, role })).nodes) inPane.add(n.backendDOMNodeId);
  }
  await cdp.detach();
  const byId = new Map(nodes.map((n) => [n.nodeId, n]));
  /**
   * Chromium (141) hands aria-valuetext over the protocol as the Latin-1
   * reading of its UTF-8 bytes ("Working…" as "Workingâ\x80¦"); the page has
   * it right. Read back, unless it is right already.
   * @param {unknown} v
   */
  const utf8 = (v) => {
    if (typeof v !== 'string' || !/[\x80-\xff]/.test(v)) return v;
    const t = Buffer.from(v, 'latin1').toString('utf8');
    return t.includes('\ufffd') ? v : t;
  };
  /** @param {any} n @returns {string[]} */
  const texts = (n) => (n.role?.value === 'StaticText' ? [n.name?.value ?? ''] : (n.childIds ?? []).flatMap((c) => texts(byId.get(c))));
  return nodes.filter((n) => !n.ignored && roles.includes(n.role?.value) && inPane.has(n.backendDOMNodeId)).map((n) => ({
    role: n.role.value,
    name: n.name?.value ?? '',
    description: n.description?.value ?? '',
    value: n.value?.value,
    ...Object.fromEntries((n.properties ?? []).filter((p) => !['labelledby', 'describedby'].includes(p.name)).map((p) => [p.name, utf8(p.value?.value)])),
    texts: texts(n),
  }));
}

describe('jobs and pairing', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  /** @type {import('playwright-core').Page} */
  let page;
  /** @type {string[]} */
  let problems;
  before(async () => {
    h = await start();
    ({ page, problems } = await h.page({ width: 1600, height: 1000 }));
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${L} cd-qr svg[role="img"]`);
  });
  after(() => h?.close());

  test('a progress bar: its name, how far, and its detail; without a value, that it is working', async () => {
    const bars = (await heard(page, ['progressbar'])).map(({ name, description, value, valuemin, valuemax }) => ({ name, description, value, valuemin, valuemax }));
    assert.deepEqual(bars, [
      { name: 'Download', description: '12 of 29 MB', value: 42, valuemin: 0, valuemax: 100 },
      { name: 'Installing PawnIO', description: '', value: undefined, valuemin: 0, valuemax: 100 },
      { name: 'Update', description: 'Installed; Candela restarts by itself.', value: 100, valuemin: 0, valuemax: 100 },
      { name: 'Download', description: 'The connection dropped at 70 %.', value: 70, valuemin: 0, valuemax: 100 },
    ]);
    const drawn = await page.evaluate((l) => {
      const all = [...document.querySelectorAll(`${l} cd-progress`)];
      const probe = document.createElement('span');
      probe.style.setProperty('color', 'var(--bad)');
      document.querySelector(l)?.append(probe);
      const bad = getComputedStyle(probe).color;
      probe.remove();
      return {
        parts: all.map((p) => p.querySelector('[role="progressbar"]')?.getAttribute('data-part')),
        filled: all.map((p) => getComputedStyle(/** @type {Element} */ (p.querySelector('.kit-progress-bar'))).scale),
        // From the page: Chromium 159 leaves it empty in the protocol's tree.
        said: all.map((p) => p.querySelector('[role="progressbar"]')?.getAttribute('aria-valuetext')),
        shown: all.map((p) => p.querySelector('.kit-progress-pct')?.textContent),
        failedIsBad: getComputedStyle(/** @type {Element} */ (all[3].querySelector('.kit-progress-bar'))).backgroundColor === bad,
      };
    }, L);
    assert.deepEqual(drawn, {
      parts: ['progress', 'progress', 'progress', 'progress'],
      filled: ['0.42 1', '1', '1', '0.7 1'],
      said: ['42 %', 'Working…', '100 %', '70 %'],
      shown: ['42 %', '', '100 %', '70 %'],
      failedIsBad: true,
    });
  });

  test('a bar follows its value, and a value it no longer knows', async () => {
    const now = () => page.evaluate((l) => {
      const t = document.querySelector(`${l} cd-progress[label="Download"] [role="progressbar"]`);
      return [t?.getAttribute('aria-valuenow'), t?.getAttribute('aria-valuetext')];
    }, L);
    await page.evaluate((l) => { /** @type {any} */ (document.querySelector(`${l} cd-progress[label="Download"]`)).value = 0.9; }, L);
    await until(page, (l) => document.querySelector(`${l} cd-progress[label="Download"] [role="progressbar"]`)?.getAttribute('aria-valuenow') === '90', L);
    assert.deepEqual(await now(), ['90', '90 %']);
    await page.evaluate((l) => { /** @type {any} */ (document.querySelector(`${l} cd-progress[label="Download"]`)).value = null; }, L);
    await until(page, (l) => !document.querySelector(`${l} cd-progress[label="Download"] [role="progressbar"]`)?.hasAttribute('aria-valuenow'), L);
    assert.deepEqual(await now(), [null, 'Working…']);
    await page.evaluate((l) => { /** @type {any} */ (document.querySelector(`${l} cd-progress[label="Download"]`)).value = 0.42; }, L);
  });

  test('steps: an ordered list; the step on now is current; done and failed say so, and a failed step what went wrong', async () => {
    const lists = await heard(page, ['list']);
    const named = lists.filter((l) => l.name.startsWith('Install steps')).map((l) => l.name);
    assert.deepEqual(named, ['Install steps', 'Install steps, failed']);
    const items = await heard(page, ['listitem']);
    const steps = await page.evaluate((l) => [...document.querySelectorAll(`${l} cd-steps`)].map((s) => ({
      tag: s.querySelector('.kit-steps')?.localName,
      states: [...s.querySelectorAll('li')].map((li) => `${li.getAttribute('data-state')}${li.getAttribute('aria-current') ? ' current' : ''}`),
    })), L);
    assert.deepEqual(steps, [
      { tag: 'ol', states: ['done', 'done', 'now current', 'next'] },
      { tag: 'ol', states: ['done', 'failed', 'next'] },
    ]);
    // The steps' items, by the texts screen readers get: the numbers and marks
    // are hidden from them. (aria-current isn't in the protocol's tree; the
    // states above check it.)
    const labels = ['Download', 'Check', 'Windows asks', 'Install'];
    const said = items.map((i) => i.texts.join('')).filter((t) => labels.some((l) => t.startsWith(l)));
    assert.deepEqual(said, [
      'Download, done', 'Check, done', 'Windows asksAllow it in the window Windows shows', 'Install',
      'Download, done', 'Check, failedThe installer’s signature doesn’t match; nothing was installed.', 'Install',
    ]);
  });

  test('steps in a row when there is room', async () => {
    const row = await page.evaluate((l) => {
      const marks = [...document.querySelectorAll(`${l} cd-steps:first-of-type .kit-step-mark`)].map((m) => m.getBoundingClientRect());
      return { tops: new Set(marks.map((r) => Math.round(r.top))).size, rightward: marks.every((r, i) => i === 0 || r.left > marks[i - 1].left) };
    }, L);
    assert.deepEqual(row, { tops: 1, rightward: true });
  });

  test('a QR code is an image named for what it holds; a blank while it loads; a message when the text is too long', async () => {
    const images = (await heard(page, ['image'])).filter((i) => i.name.startsWith('QR code')).map((i) => i.name);
    assert.deepEqual(images, ['QR code: Pairing link', 'QR code: Pairing link']);
    const codes = await page.evaluate((l) => [...document.querySelectorAll(`${l} cd-qr`)].map((q) => {
      const svg = q.querySelector('svg');
      return {
        part: svg?.getAttribute('data-part') ?? null,
        hidden: svg?.getAttribute('aria-hidden') ?? null,
        message: q.querySelector('.kit-qr-problem')?.textContent ?? null,
        caption: q.querySelector('.kit-qr-caption')?.textContent ?? null,
      };
    }), L);
    assert.deepEqual(codes, [
      { part: 'qr', hidden: null, message: null, caption: 'Point the phone’s camera at it to open Candela there.' },
      { part: 'qr', hidden: null, message: null, caption: 'Small, and more of it may be lost: level H.' },
      { part: 'qr', hidden: 'true', message: null, caption: 'Blank while the link loads.' },
      { part: null, hidden: null, message: 'Too long for a QR code.', caption: 'Too long a text.' },
    ]);
  });

  test('a QR code: dark modules on a light plate in both themes, each module a whole number of pixels', async () => {
    const look = await page.evaluate(([l, d]) => {
      /** @param {string} pane */
      const plates = (pane) => [...document.querySelectorAll(`${pane} cd-qr svg`)].map((svg) => {
        const modules = Number(svg.getAttribute('viewBox')?.split(' ')[2]);
        const width = svg.getBoundingClientRect().width;
        const path = svg.querySelector('path');
        return { plate: getComputedStyle(svg).backgroundColor, ink: path ? getComputedStyle(path).fill : null, perModule: width / modules };
      });
      return { light: plates(l), dark: plates(d) };
    }, [L, D]);
    for (const p of [...look.light, ...look.dark]) assert.ok(Number.isInteger(p.perModule) && p.perModule >= 2, `${p.perModule} px a module`);
    // The codes alike in both themes; the blank in each theme's own colours.
    assert.deepEqual(look.dark.slice(0, 2).map((p) => [p.plate, p.ink]), look.light.slice(0, 2).map((p) => [p.plate, p.ink]));
    assert.notEqual(look.dark[2].plate, look.light[2].plate);
    const [r, g, b] = (look.dark[0].plate.match(/\d+/g) ?? []).map(Number);
    assert.ok(r > 200 && g > 200 && b > 200, `a light plate in the dark theme: ${look.dark[0].plate}`);
  });

  test('a QR code follows its text: a shorter one, a smaller symbol', async () => {
    await page.evaluate((l) => { /** @type {any} */ (document.querySelector(`${l} cd-qr`)).value = 'http://192.168.1.20:7777/'; }, L);
    await until(page, (l) => document.querySelector(`${l} cd-qr svg`)?.getAttribute('viewBox') === '0 0 33 33', L);
    const size = await page.evaluate((l) => {
      const q = /** @type {HTMLElement} */ (document.querySelector(`${l} cd-qr`));
      return { width: q.getBoundingClientRect().width, modules: getComputedStyle(q).getPropertyValue('--kit-qr-modules') };
    }, L);
    assert.equal(size.modules, '33');
    assert.ok(Number.isInteger(size.width / 33), `${size.width} px for 33 modules`);
    await page.evaluate((l) => { /** @type {any} */ (document.querySelector(`${l} cd-qr`)).value = 'http://192.168.1.20:7777/pair?code=7KQM-4XRT-9WPC-H2NB-6DFA'; }, L);
  });

  test('nothing went wrong on the way', () => {
    assert.deepEqual(problems, []);
  });
});

describe('jobs and pairing on a phone', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start(); });
  after(() => h?.close());

  test('the steps go one under the other; the codes fit; the page is no wider', async () => {
    const { page, problems, context } = await h.page({ width: 390, height: 844, touch: true });
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector(`${L} cd-qr svg[role="img"]`);
    const phone = await page.evaluate((l) => {
      const marks = [...document.querySelectorAll(`${l} cd-steps:first-of-type .kit-step-mark`)].map((m) => m.getBoundingClientRect());
      const codes = [...document.querySelectorAll(`${l} cd-qr`)].map((q) => q.getBoundingClientRect());
      const card = /** @type {Element} */ (document.querySelector(`${l} cd-card[heading="Pairing"]`)).getBoundingClientRect();
      return {
        lefts: new Set(marks.map((r) => Math.round(r.left))).size,
        downward: marks.every((r, i) => i === 0 || r.top > marks[i - 1].bottom),
        codesFit: codes.every((r) => r.left >= card.left && r.right <= card.right),
        wider: document.documentElement.scrollWidth > window.innerWidth,
      };
    }, L);
    assert.deepEqual(phone, { lefts: 1, downward: true, codesFit: true, wider: false });
    assert.deepEqual(problems, []);
    await context.close();
  });
});
