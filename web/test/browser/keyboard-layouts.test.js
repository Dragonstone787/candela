// Keyboard › Layouts (#/keyboard/layouts) in the whole website, on a pretend Windows with a
// German and a US keyboard in the user's list: the ready-made layouts, drawn and added
// with one click; the editor, with two keys changed over by clicks or on the real keyboard,
// and accents that type at once; the user's own, changed, put back and removed; how each
// ends when Windows doesn't get its permission; the module off; another
// computer, Linux, and a phone.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, smallTargets, start, unnamedControls, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

const CODES = ('Backquote Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Digit0 Minus Equal '
  + 'KeyQ KeyW KeyE KeyR KeyT KeyY KeyU KeyI KeyO KeyP BracketLeft BracketRight KeyA KeyS KeyD KeyF KeyG KeyH KeyJ KeyK KeyL Semicolon Quote Backslash '
  + 'IntlBackslash KeyZ KeyX KeyC KeyV KeyB KeyN KeyM Comma Period Slash').split(' ');
const [US, GERMAN, COLEMAK, DVORAK, INTERNATIONAL, JAPANESE] = ['00000409', '00000407', '00060409', '00010409', '00020409', '00000411'];
/** What each key types, alone, with Shift and with AltGr, in the order of CODES. @type {Record<string, string>} */
const SIGNS = {
  [US]: '`~ 1! 2@ 3# 4$ 5% 6^ 7& 8* 9( 0) -_ =+ qQ wW eE rR tT yY uU iI oO pP [{ ]} aA sS dD fF gG hH jJ kK lL ;: \'" \\| \\| zZ xX cC vV bB nN mM ,< .> /?',
  [GERMAN]: '^° 1! 2"² 3§³ 4$ 5% 6& 7/{ 8([ 9)] 0=} ß?\\ ´` qQ@ wW eE€ rR tT zZ uU iI oO pP üÜ +*~ aA sS dD fF gG hH jJ kK lL öÖ äÄ #\' <>| yY xX cC vV bB nN mMµ ,; .: -_',
  [COLEMAK]: '`~ 1! 2@ 3# 4$ 5% 6^ 7& 8* 9( 0) -_ =+ qQ wW fF pP gG jJ lL uU yY ;: [{ ]} aA rR sS tT dD hH nN eE iI oO \'" \\| \\| zZ xX cC vV bB kK mM ,< .> /?',
  [DVORAK]: '`~ 1! 2@ 3# 4$ 5% 6^ 7& 8* 9( 0) [{ ]} \'" ,< .> pP yY fF gG cC rR lL /? =+ aA oO eE uU iI dD hH tT nN sS -_ \\| \\| ;: qQ jJ kK xX bB mM wW vV zZ',
  [INTERNATIONAL]: '`~ 1!¡ 2@² 3#³ 4$¤ 5%€ 6^¼ 7&½ 8*¾ 9(‘ 0)’ -_¥ =+× qQä wWå eEé rR® tTþ yYü uUú iIí oOó pPö [{« ]}» aAá sSß dDð fF gG hH jJ kK lLø ;:¶ \'"´ \\|¬ \\| zZæ xX cC© vV bB nNñ mMµ ,<ç .> /?¿',
};
/** The signs that wait for the next letter. @type {Record<string, string>} */
const DEAD = { [GERMAN]: '^´`', [INTERNATIONAL]: '`~^\'"' };
const NAMES = { [COLEMAK]: 'Colemak', [GERMAN]: 'German', [JAPANESE]: 'Japanese', [DVORAK]: 'United States-Dvorak', [INTERNATIONAL]: 'United States-International', [US]: 'US' };

/** What a layout's keys type, as `POST /api/keyboard/preview` answers. @param {{ base: string, letters?: string | null, swaps?: [string, string][], accents_at_once?: boolean }} shape */
function draw({ base, letters = null, swaps = [], accents_at_once: atOnce = false }) {
  const signs = (/** @type {string} */ id) => SIGNS[id].split(' ');
  const own = signs(base);
  /** For each place, the place in `base` whose key it has. */
  const from = CODES.map((_, i) => i);
  if (letters) {
    const [mine, theirs] = [own, signs(letters)].map((all) => new Map(all.flatMap((s, i) => (/^[a-z]/.test(s) ? [[s[0], i]] : []))));
    const [taken, given] = [new Set(theirs.values()), new Set(mine.values())];
    for (const [c, i] of theirs) from[i] = mine.get(c);
    // A key that lost its place gets one of those the letters left.
    const free = [...given].filter((i) => !taken.has(i));
    [...taken].filter((i) => !given.has(i)).forEach((i, n) => { from[free[n]] = i; });
  }
  for (const [a, b] of swaps) {
    const [i, j] = [CODES.indexOf(a), CODES.indexOf(b)];
    [from[i], from[j]] = [from[j], from[i]];
  }
  const accents = DEAD[base] ?? '';
  const keys = CODES.map((code, i) => {
    const [plain, shift, altgr] = [0, 1, 2].map((n) => {
      const text = [...own[from[i]]][n];
      return text ? { text, ...(!atOnce && accents.includes(text) ? { accent: true } : {}) } : null;
    });
    return { code, changed: from[i] !== i || (atOnce && [...own[i]].some((c) => accents.includes(c))), plain, shift, altgr, shift_altgr: null };
  });
  return { keys, moved: from.flatMap((f, i) => (f === i ? [] : [[...own[i]][0].toUpperCase()])), accents: !!accents };
}

/**
 * The service on such a PC. `layouts`: those there are, each `{ name, base, … , state? }`;
 * `ends`: how the next changes end ("done" once there is none).
 * @param {{ layouts?: any[], ends?: any[], installed?: boolean }} [o]
 */
function windows({ layouts = [], ends = [], installed = true } = {}) {
  let next = 1;
  const full = (/** @type {any} */ l) => {
    const shape = { base: l.base, letters: l.letters ?? null, swaps: l.swaps ?? [], accents_at_once: !!l.accents_at_once };
    return { id: l.id ?? `l${next++}`, name: l.name, ...shape, language: l.language ?? null, instead: !!l.instead, state: l.state ?? 'on', languages: ['de-DE'], moved: draw(shape).moved, known: l.known !== false };
  };
  const state = { layouts: layouts.map(full), busy: false, installed, /** The change that waits for Windows. @type {(() => void) | null} */ wait: null, slow: false };
  /** @param {any} [result] */
  const view = (result) => (state.installed ? {
    available: true, busy: state.busy, error: null, layouts: state.layouts,
    windows: Object.entries(NAMES).map(([id, name]) => ({ id, name, mine: id === US || id === GERMAN, usable: id !== JAPANESE })),
    languages: [{ tag: 'de-DE', layouts: [GERMAN] }, { tag: 'en-US', layouts: [US] }],
    ...(result ? { result } : {}),
  } : reply(404, { error: 'the Keyboard layouts module is off (Modules page)' }));
  /** @param {string} id @param {(ok: boolean) => void} change */
  const ended = async (id, change) => {
    if (state.slow) await new Promise((go) => { state.wait = () => go(undefined); });
    const { code = 'done', error = null } = ends.shift() ?? {};
    change(code === 'done');
    return view({ id, code, error });
  };
  /** @type {Record<string, unknown>} */
  const api = {
    'GET /api/keyboard': () => view(),
    'POST /api/keyboard/preview': (/** @type {any} */ { body }) => draw(body),
    'POST /api/keyboard/layouts': (/** @type {any} */ { body }) => {
      const l = full({ ...body, id: `l${next++}` });
      return ended(l.id, (ok) => { state.layouts = [...state.layouts, { ...l, state: ok ? 'on' : 'missing' }]; });
    },
    'PUT /api/modules/keyboard_layouts': () => { state.installed = true; return {}; },
  };
  const own = {
    PUT: (/** @type {string} */ id) => (/** @type {any} */ { body }) => ended(id, (ok) => {
      state.layouts = state.layouts.map((l) => (l.id === id ? full({ ...body, id, state: ok ? 'on' : 'changed' }) : l));
    }),
    DELETE: (/** @type {string} */ id) => () => ended(id, () => { state.layouts = state.layouts.filter((l) => l.id !== id); }),
  };
  return {
    state,
    api: new Proxy(api, {
      get: (t, k) => {
        const m = typeof k === 'string' ? /^(PUT|DELETE) \/api\/keyboard\/layouts\/(l\d+)$/.exec(k) : null;
        return m ? own[/** @type {'PUT' | 'DELETE'} */ (m[1])](m[2]) : t[/** @type {string} */ (k)];
      },
    }),
  };
}
const usGerman = { name: 'US with German letters', base: US, letters: GERMAN };

describe('keyboard layouts', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /** @param {{ api: any }} svc @param {Parameters<typeof h.page>[0] & { more?: Record<string, unknown> }} [how] */
  async function site(svc, { more, ...how } = {}) {
    const base = pretend(more);
    const api = new Proxy(base, { get: (t, k) => svc.api[/** @type {string} */ (k)] ?? t[/** @type {string} */ (k)] });
    const p = await h.page({ width: 1280, height: 1100, api, ...how });
    await liveService(p.page);
    await p.page.goto(`${h.url}/#/keyboard/layouts`);
    await shows(p.page, 'keyboard');
    /** What was sent to change something, in order. */
    const sent = () => p.calls.filter((c) => /\/api\/keyboard\/layouts|\/api\/modules/.test(c.path) && c.method !== 'GET').map((c) => [c.method, c.path.replace('/api/keyboard/layouts', ''), c.body]);
    /** @param {RegExp} [expected]  What the browser's console says of answers the test is about. */
    const end = async (expected) => {
      assert.deepEqual(real(p.problems).filter((x) => !expected?.test(x)), []);
      await p.context.close();
    };
    return { ...p, sent, end };
  }

  /** The ready-made layouts: the name of each, what it is for, and the keys its drawing marks. @param {import('playwright-core').Page} page */
  const cards = (page) => page.evaluate(() => [...document.querySelectorAll('cd-keyboard-layouts cd-card')].map((c) => [
    c.getAttribute('heading'), c.getAttribute('help'), [...c.querySelectorAll('cd-keyboard [data-changed]')].map((k) => k.textContent).join(''),
  ]));
  /** The user's own: name, what it is made from, and its state. @param {import('playwright-core').Page} page */
  const rows = (page) => page.evaluate(() => [...document.querySelectorAll('cd-list[label="Your layouts"] cd-item')].map((r) => [
    /** @type {any} */ (r).heading, /** @type {any} */ (r).description, r.querySelector('cd-badge')?.textContent?.trim(),
  ]));
  const closed = (/** @type {import('playwright-core').Page} */ page) => until(page, () => !document.querySelector('dialog[open]'));
  /** What the key at a place in the open editor is called. @param {import('playwright-core').Page} page @param {string} code */
  const keyAt = (page, code) => page.locator(`dialog[open] cd-keyboard [data-code="${code}"]`);
  /** @param {import('playwright-core').Page} page @param {string} code @param {string} name */
  const keyIs = (page, code, name) => until(page, ([c, want]) => document.querySelector(`dialog[open] cd-keyboard [data-code="${c}"]`)?.getAttribute('aria-label') === want, [code, name]);
  const field = (/** @type {import('playwright-core').Page} */ page, /** @type {string} */ name) => page.getByRole('dialog').getByRole('combobox', { name });
  const says = (/** @type {import('playwright-core').Page} */ page, /** @type {string | RegExp} */ text) => page.getByText(text).first().waitFor();

  test('ready-made ones for what is printed on the keyboard: each drawn, added with one click', async () => {
    const svc = windows();
    const { page, sent, end } = await site(svc);
    await until(page, () => document.querySelectorAll('cd-keyboard-layouts cd-card').length === 5);
    // The user's list has a German keyboard and a US one: the German one is what they type on.
    const printed = page.getByRole('combobox', { name: 'Printed on your keyboard' });
    assert.equal(await printed.evaluate((s) => /** @type {HTMLSelectElement} */ (s).selectedOptions[0].label), 'German');
    assert.equal((await printed.locator('option').allTextContents()).some((o) => /Japanese/.test(o)), false, 'its file can’t be used');
    const all = await cards(page);
    assert.deepEqual(all.map((c) => c[0]), ['US with German letters', 'US with accents, German letters', 'German (no dead keys)', 'German with Colemak letters', 'German with Dvorak letters']);
    assert.deepEqual(all[0].slice(1), ['US signs for programming, with the letters where your keyboard has them.', 'ZY']);
    assert.match(String(all[1][1]), /AltGr types ä, ö, ß, and ü/);
    assert.match(String(all[2][1]), /^\^, ´, and ` type at once/);
    assert.equal(await page.locator('cd-card cd-keyboard').first().getAttribute('label'), 'Y and Z moved');

    svc.state.slow = true;
    await page.getByRole('button', { name: 'Add US with German letters' }).click();
    await says(page, 'Windows asks for your permission now. After that it can take a few seconds, as Windows checks the new file first.');
    assert.equal(await page.getByRole('button', { name: 'Add German (no dead keys)' }).isDisabled(), true, 'one change at a time');
    svc.state.slow = false;
    svc.state.wait?.();
    await says(page, '“US with German letters” is in your list: Win+Space changes to it.');
    assert.deepEqual(sent(), [['POST', '', { name: 'US with German letters', base: US, letters: GERMAN, swaps: [], accents_at_once: false, language: null, instead: false }]]);
    assert.deepEqual(await rows(page), [['US with German letters', 'US · letters as on German · Y and Z moved', 'On']]);
    assert.equal(await page.locator('cd-card').first().getByText('In your layouts').count(), 1);
    // The user's own come first now.
    assert.deepEqual(await page.locator('cd-keyboard-layouts > cd-section').evaluateAll((s) => s.map((x) => x.getAttribute('heading'))), ['Your layouts', 'Ready-made']);
    // With a US keyboard nothing moves in the US layout, and it has no accents: no such cards.
    await printed.selectOption({ label: 'US' });
    await until(page, () => document.querySelector('cd-keyboard-layouts cd-card')?.getAttribute('heading') === 'US with accents');
    assert.deepEqual((await cards(page)).map((c) => c[0]), ['US with accents', 'German with US letters', 'US with Colemak letters', 'US with Dvorak letters']);
    assert.deepEqual(await unnamedControls(page), []);
    await end();
  });

  test('a layout of one’s own: two keys changed over by clicks, by pressing them, and undone; the name follows until one is written', async () => {
    const { page, sent, end } = await site(windows());
    await page.getByRole('button', { name: 'New layout' }).click();
    const dialog = page.getByRole('dialog');
    const name = dialog.getByRole('textbox', { name: 'Name' });
    const save = dialog.getByRole('button', { name: 'Save', exact: true });
    await says(page, 'Nothing is different yet: choose which keyboard the letters go by, or change two keys over.');
    assert.equal(await name.inputValue(), 'German (my keys)');
    assert.equal(await save.isDisabled(), true);
    await field(page, 'Types like').selectOption({ label: 'US' });
    await keyIs(page, 'KeyY', 'Y');
    assert.equal(await name.inputValue(), 'US (my keys)');
    assert.equal(await dialog.getByRole('switch', { name: 'Accent keys' }).count(), 0, 'the US layout has none');
    // By clicks; the first one is told to screen readers.
    await keyAt(page, 'KeyY').click();
    assert.equal(await dialog.locator('cd-keyboard [role="status"]').innerText(), 'Y is picked. Pick the key to change it over with.');
    await keyAt(page, 'KeyZ').click();
    await keyIs(page, 'KeyY', 'Z, changed');
    await says(page, '2 keys type something else than in US.');
    // On the real keyboard, by where the keys are; Escape lets go of the first.
    await page.keyboard.press('KeyA');
    await page.keyboard.press('Escape');
    assert.equal(await page.getByRole('dialog').count(), 1);
    await page.keyboard.press('KeyA');
    await page.keyboard.press('KeyS');
    await keyIs(page, 'KeyA', 'S, changed');
    await dialog.getByRole('button', { name: 'Undo' }).click();
    await keyIs(page, 'KeyA', 'A');
    // The same two again undo it too, and all go back at once.
    await keyAt(page, 'KeyQ').click();
    await keyAt(page, 'KeyW').click();
    await keyIs(page, 'KeyQ', 'W, changed');
    await dialog.getByRole('button', { name: 'Put my changes back' }).click();
    await keyIs(page, 'KeyQ', 'Q');
    await keyIs(page, 'KeyY', 'Y');
    // The letters of the German layout do the same as the first swap.
    await field(page, 'Letters as on').selectOption({ label: 'German' });
    await keyIs(page, 'KeyY', 'Z, changed');
    assert.equal(await name.inputValue(), 'US with German letters');
    await name.fill('Coding');
    await field(page, 'Types like').selectOption({ label: 'United States-International' });
    await dialog.getByRole('switch', { name: 'Accent keys' }).click();
    await keyIs(page, 'Quote', "' \" ´, changed");
    assert.equal(await name.inputValue(), 'Coding', 'the user’s own name stays');
    await field(page, 'Language').selectOption({ label: 'German (Germany)' });
    // Drawn as a German keyboard is; an American one has no key beside the left Shift.
    assert.equal(await keyAt(page, 'IntlBackslash').count(), 1);
    await dialog.getByRole('radio', { name: 'American' }).check({ force: true });
    await keyAt(page, 'IntlBackslash').waitFor({ state: 'detached' });
    assert.deepEqual(await unnamedControls(page), []);
    await save.click();
    await closed(page);
    assert.deepEqual(sent(), [['POST', '', { name: 'Coding', base: INTERNATIONAL, letters: GERMAN, swaps: [], accents_at_once: true, language: 'de-DE', instead: false }]]);
    assert.deepEqual(await rows(page), [['Coding', 'United States-International · letters as on German · Y and Z moved · accents type at once', 'On']]);
    await end();
  });

  test('a layout is changed, kept when Windows gets no permission, and removed after asking', async () => {
    const svc = windows({ layouts: [{ ...usGerman, instead: true }], ends: [{ code: 'declined' }, {}] });
    const { page, sent, end } = await site(svc);
    await page.getByRole('button', { name: /^US with German letters/ }).first().click();
    const dialog = page.getByRole('dialog', { name: 'US with German letters' });
    await keyIs(page, 'KeyY', 'Z, changed');
    assert.equal(await dialog.getByRole('switch', { name: 'In place of US' }).isChecked(), true);
    // Closing with a change asks.
    await dialog.getByRole('textbox', { name: 'Name' }).fill('Mine');
    await page.keyboard.press('Escape');
    await says(page, /the changes to “US with German letters”/);
    await page.getByRole('button', { name: /^Keep/ }).click();
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await says(page, 'Windows didn’t get your permission, so this PC keeps what it had. Your layout is kept here; save it again for another try.');
    assert.deepEqual(await rows(page), [['Mine', 'US · letters as on German · Y and Z moved', 'Change not applied']]);
    // It is saved here, so closing loses nothing; its row applies it.
    await page.keyboard.press('Escape');
    await closed(page);
    await page.getByRole('button', { name: 'Apply the change: Mine' }).click();
    await until(page, () => document.querySelector('cd-list[label="Your layouts"] cd-badge')?.textContent?.trim() === 'On');
    assert.deepEqual(sent().map((s) => [s[0], s[1], /** @type {any} */ (s[2]).name]), [['PUT', '/l1', 'Mine'], ['PUT', '/l1', 'Mine']]);
    await page.getByRole('button', { name: /^Mine/ }).first().click();
    await page.getByRole('dialog').getByRole('button', { name: 'Remove' }).click();
    await says(page, 'It leaves your list of keyboards and this PC, and US comes back into your list. Windows asks for your permission.');
    await page.getByRole('dialog', { name: 'Remove “Mine”?' }).getByRole('button', { name: 'Remove' }).click();
    await closed(page);
    await says(page, '“Mine” is gone.');
    await says(page, 'None yet');
    assert.deepEqual(sent().at(-1)?.slice(0, 2), ['DELETE', '/l1']);
    await end();
  });

  test('each layout says how it is on this PC, and one click puts that right', async () => {
    const svc = windows({
      layouts: [
        { ...usGerman, name: 'Off', state: 'off' }, { ...usGerman, name: 'Missing', state: 'missing' },
        { name: 'Far', base: GERMAN, letters: DVORAK, known: false },
      ],
      ends: [{ code: 'declined' }, { code: 'failed', error: 'Windows is busy' }, { code: 'still_used' }],
    });
    const { page, sent, end } = await site(svc);
    await until(page, () => document.querySelectorAll('cd-list[label="Your layouts"] cd-item').length === 3);
    assert.deepEqual((await rows(page)).map((r) => [r[0], r[2]]), [['Off', 'Not in your list'], ['Missing', 'Not on this PC'], ['Far', 'On']]);
    assert.match(String((await rows(page))[2][1]), /^German · letters as on Dvorak · \d+ keys moved$/);
    await says(page, 'This PC has it, but your settings don’t: another account made it, or your settings were started anew since.');
    await page.getByRole('button', { name: 'Put in my list: Off' }).click();
    await says(page, 'Windows didn’t get your permission, so this PC keeps what it had.');
    await page.getByRole('button', { name: 'Put on this PC: Missing' }).click();
    await says(page, 'Windows didn’t let Candela do it: Windows is busy');
    assert.deepEqual(sent().map((s) => s[1]), ['/l1', '/l2']);
    // Another account that is signed in still has it: out of this user's list all the same.
    await page.getByRole('button', { name: /^Far/ }).first().click();
    await page.getByRole('dialog').getByRole('button', { name: 'Remove' }).click();
    await page.getByRole('dialog', { name: 'Remove “Far”?' }).getByRole('button', { name: 'Remove' }).click();
    await closed(page);
    await says(page, 'It is out of your list. Another account that is signed in still has it, so it stays on this PC.');
    // A change someone started elsewhere: the page waits for it.
    svc.state.busy = true;
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await says(page, 'A layout is being changed. If Windows asks for permission, its window may be behind this one.');
    assert.equal(await page.getByRole('button', { name: 'New layout' }).isDisabled(), true);
    svc.state.busy = false;
    await until(page, () => !/A layout is being changed/.test(document.body.textContent ?? ''));
    await end();
  });

  test('while its module is off there is one button to turn it on', async () => {
    const { page, sent, end } = await site(windows({ installed: false }));
    await says(page, 'Layouts with the keys where you want them');
    assert.equal(await page.getByRole('link', { name: 'About the module' }).getAttribute('href'), '#/modules/keyboard_layouts');
    await page.getByRole('button', { name: 'Turn on' }).click();
    await until(page, () => document.querySelectorAll('cd-keyboard-layouts cd-card').length === 5);
    assert.deepEqual(sent(), [['PUT', '/api/modules/keyboard_layouts', { installed: true }]]);
    await end();
  });

  test('in German the off page names the module as the module list does', async () => {
    const appearance = /** @type {() => Promise<any>} */ (pretend()['GET /api/appearance']);
    const { page, end } = await site(windows({ installed: false }), { more: { 'GET /api/appearance': async () => ({ ...(await appearance()), language: 'de' }) } });
    await says(page, 'Das Modul „Tastaturlayouts“ macht eigene Windows-Layouts');
    assert.equal(/Keyboard layouts/.test(await page.locator('cd-keyboard-layouts').innerText()), false);
    await end();
  });

  test('where there are none: on Linux, on another computer, with an older service, and what Windows can’t tell', async () => {
    const status = /** @type {Record<string, unknown>} */ (pretend()['/api/status']);
    const none = { layouts: [], windows: [], languages: [], busy: false, error: null };
    for (const [more, text] of /** @type {[Record<string, unknown>, string][]} */ ([
      [{ '/api/keyboard': { ...none, available: false } }, 'Keyboard layouts are for Windows.'],
      [{ '/api/status': { ...status, this_pc: false } }, 'Keyboard layouts can be made and changed on the PC Candela runs on.'],
      [{ '/api/keyboard': reply(404, {}) }, 'Keyboard layouts need a newer version of the Candela service.'],
      [{ '/api/keyboard': { ...none, available: true, error: 'the list of layouts can’t be read' } }, 'the list of layouts can’t be read'],
    ])) {
      const { page, calls, end } = await site({ api: {} }, { more });
      await says(page, text);
      assert.equal(await page.getByRole('button', { name: 'New layout' }).count(), 0);
      if ('/api/status' in more) assert.deepEqual(calls.filter((c) => c.path === '/api/keyboard'), [], 'it isn’t even asked');
      await end();
    }
  });

  test('on a phone: one card under the other, and the editor’s keys are big enough', async () => {
    const { page, end } = await site(windows({ layouts: [usGerman] }), { width: 390, height: 844, touch: true });
    await until(page, () => document.querySelectorAll('cd-keyboard-layouts cd-card').length === 5);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    assert.equal(await page.evaluate(() => new Set([...document.querySelectorAll('cd-keyboard-layouts cd-card')].map((c) => Math.round(c.getBoundingClientRect().left))).size), 1);
    await page.getByRole('button', { name: 'New layout' }).click();
    await keyIs(page, 'KeyY', 'Z');
    // (The "?" beside a label: kit-touch.test.js.)
    const { count, small } = await smallTargets(page, { within: 'dialog[open]', except: 'cd-help' });
    assert.ok(count > 50, `${count} controls`);
    assert.deepEqual(small, []);
    await end();
  });
});
