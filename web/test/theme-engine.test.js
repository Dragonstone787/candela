// The theme engine (js/theme/engine.js, docs/develop/themes.md):
// Candela Light and Dark give the tokens of css/tokens.css exactly, no role of a
// built-in or bundled theme is below its contrast target, T3 Code's themes keep
// T3 Code's colours, and the worked examples stay as they are
// (golden files in test/fixtures/theme-golden/; UPDATE_GOLDEN=1 writes them again
// after a deliberate change).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync, writeFileSync, mkdirSync } from 'node:fs';
import {
  contrast, dist, fromTwo, harvest, hex, hexa, lch, MAP, ownKey, parse, resolve, ROLES, SERIES_KEYS, SHADOWS, STATES_APART, statesApart, toVsCode, workbench,
} from '../js/theme/engine.js';

const ROOT = new URL('../../', import.meta.url);
const read = (/** @type {string} */ path) => readFileSync(new URL(path, ROOT), 'utf8');
const BUILTIN = 'crates/candela-daemon/src/themes/builtin/';
const BUNDLED = 'crates/candela-daemon/src/themes/bundled/';
const T3 = 'crates/candela-daemon/src/themes/t3/';
const GOLDEN = new URL('fixtures/theme-golden/', import.meta.url);

/** @param {string} dir */
const themesIn = (dir) => readdirSync(new URL(dir, ROOT)).filter((f) => f.endsWith('.json')).sort()
  .map((f) => ({ id: f.slice(0, -5), ...JSON.parse(read(dir + f)) }));
const builtIn = themesIn(BUILTIN);
/** The bundled themes as the service ships them: the colours Candela keeps, and each palette. */
const bundled = themesIn(BUNDLED);
/** T3 Code's themes, made from its palette file by scripts/bundle-t3-themes.sh. */
const t3 = themesIn(T3);
const byId = (/** @type {string} */ id) => {
  const t = [...builtIn, ...t3, ...bundled].find((x) => x.id === id);
  assert.ok(t, `no theme ${id}`);
  return t;
};

/** The declarations of a block of tokens.css, by name. @param {string} css @param {string} opener */
function block(css, opener) {
  const lines = css.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, ' ')).split('\n');
  const start = lines.indexOf(opener);
  assert.ok(start >= 0, `tokens.css has no block ${opener}`);
  const end = `${opener.match(/^\s*/)?.[0]}}`;
  /** @type {Record<string, string>} */
  const out = {};
  for (let i = start + 1; i < lines.length && lines[i] !== end; i++) {
    const m = /^\s*--([\w-]+)\s*:\s*(.+);\s*$/.exec(lines[i]);
    if (m) out[m[1]] = m[2].trim();
  }
  return out;
}
/**
 * A colour value as numbers, to compare forms that mean the same colour:
 * '#4cc38a', 'rgb(76 195 138 / 0.35)', 'rgba(76, 195, 138, 0.35)' and
 * 'color-mix(in srgb, var(--ok) 35%, transparent)'.
 * @param {string} v @param {Record<string, string>} vars
 */
function colourOf(v, vars) {
  const mixed = /^color-mix\(in srgb, var\(--([\w-]+)\) (\d+)%, transparent\)$/.exec(v);
  const c = mixed ? parse(vars[mixed[1]]) : parse(v);
  assert.ok(c, `not a colour: ${v}`);
  const a = mixed ? Number(mixed[2]) / 100 : c.a;
  return `${hex(c)} ${a.toFixed(3)}`;
}

test('colours parse and print', () => {
  assert.deepEqual(parse('#abc'), parse('#aabbcc'));
  assert.equal(hexa(/** @type {any} */ (parse('#11223380'))), '#11223380');
  assert.equal(parse('rgb(76 195 138 / 0.35)')?.a, 0.35);
  assert.equal(hex(/** @type {any} */ (parse('rgba(255, 0, 0, 0.5)'))), '#ff0000');
  assert.equal(parse('red'), null);
  assert.equal(parse('#12345'), null);
  assert.equal(parse('url(x)'), null);
  assert.ok(Math.abs(contrast(/** @type {any} */ (parse('#000')), /** @type {any} */ (parse('#fff'))) - 21) < 1e-9);
});

test('Candela Light and Candela Dark give the tokens of css/tokens.css exactly', () => {
  const css = read('web/css/tokens.css');
  const blocks = {
    'candela-light': block(css, ':root, [data-theme="light"] {'),
    'candela-dark': block(css, '[data-theme="dark"] {'),
  };
  // The dark system theme's block is the same as data-theme="dark".
  assert.deepEqual(block(css, '  :root:not([data-theme="light"]) {'), blocks['candela-dark']);
  for (const [id, vars] of Object.entries(blocks)) {
    const r = resolve(byId(id));
    assert.deepEqual(r.nudges, [], `${id} needs no nudges`);
    for (const role of [...ROLES, ...SHADOWS]) {
      assert.ok(role in vars, `${role} isn't in tokens.css`);
      if (role.startsWith('shadow-')) assert.equal(r.roles[role], vars[role], `${id} ${role}`);
      else assert.equal(colourOf(r.roles[role], r.roles), colourOf(vars[role], vars), `${id} ${role}: engine ${r.roles[role]}, tokens.css ${vars[role]}`);
    }
  }
});

test('graphite makes the accent ink, as tokens.css does', () => {
  for (const id of ['candela-light', 'candela-dark']) {
    const r = resolve(byId(id), { accent: 'graphite' });
    assert.equal(r.roles.accent, r.roles.text);
    assert.equal(r.roles['on-accent'], r.roles.canvas);
    assert.equal(r.roles['accent-soft'], r.roles.hover);
    assert.equal(r.roles['accent-line'], r.roles['line-strong']);
    assert.equal(r.roles.focus, r.roles.text);
  }
});

test('every built-in and bundled theme resolves all 67 roles, and none is below its contrast target', () => {
  assert.equal(ROLES.length, 67);
  assert.ok(builtIn.length === 3, `built-in: ${builtIn.map((t) => t.id)}`);
  assert.ok(bundled.length >= 14, `bundled: ${bundled.map((t) => t.id)}`);
  assert.equal(t3.length, 12, `T3 Code's: ${t3.map((t) => t.id)}`);
  for (const theme of [...builtIn, ...t3, ...bundled]) {
    const r = resolve(theme);
    for (const role of [...ROLES, ...SHADOWS]) assert.ok(r.roles[role], `${theme.id}: ${role}`);
    for (const role of ROLES) assert.ok(parse(r.roles[role]), `${theme.id}: ${role} = ${r.roles[role]}`);
    const low = r.pairs.filter((p) => p.ratio < p.target);
    assert.deepEqual(low, [], `${theme.id}: below the target`);
    assert.ok(r.pairs.length >= 30, `${theme.id}: ${r.pairs.length} pairs checked`);
  }
});

test('T3 Code’s themes keep T3 Code’s colours for the roles it names, and its VS Code keys are those the roles write', () => {
  for (const theme of t3) {
    const own = Object.keys(theme.colors).filter((k) => k.startsWith('candela.'));
    const mapped = ROLES.filter((role) => own.includes(ownKey(role)));
    assert.equal(mapped.length, 18, `${theme.id}: ${mapped}`);
    assert.equal(own.length, mapped.length, `${theme.id}: an own key that is no role's`);
    // With the nudges off, each of those roles is T3 Code's colour, as it is.
    const off = resolve(theme, { nudges: false });
    assert.deepEqual(off.nudges, [], `${theme.id}: nothing moved`);
    for (const role of mapped) assert.equal(off.roles[role], hex(/** @type {any} */ (parse(theme.colors[ownKey(role)]))), `${theme.id}: ${role}`);
    // The VS Code keys: what Export for VS Code would write for those roles, so the theme looks the same in VS Code.
    const wb = workbench(off);
    const keys = Object.keys(theme.colors).filter((k) => !k.startsWith('candela.'));
    assert.equal(keys.length, 45, `${theme.id}: ${keys.length} VS Code keys`);
    for (const k of keys) assert.equal(hexa(/** @type {any} */ (parse(theme.colors[k]))), hexa(/** @type {any} */ (parse(wb[k]))), `${theme.id}: ${k}`);
    assert.deepEqual(Object.keys(wb).filter((k) => !keys.includes(k)).sort(), ['gitDecoration.addedResourceForeground', 'testing.iconPassed'],
      `${theme.id}: only the keys of roles T3 Code has no colour for are left out`);
  }
  // Two colours as T3 Code's file gives them: a hex one, and one in OKLCH as a browser shows it.
  assert.equal(byId('t3-code-light').colors['candela.canvas'], '#fcfcfcff');
  assert.equal(byId('t3-ocean-dark').colors['candela.accent'], '#5bd0d6ff');
});

test('no card colour of a reading looks like OK, warning or bad, in any theme Candela comes with', () => {
  const css = read('web/css/tokens.css');
  for (const vars of [block(css, ':root, [data-theme="light"] {'), block(css, '[data-theme="dark"] {')]) {
    for (const kind of ['temperature', 'load', 'fan', 'power', 'clock', 'game']) {
      for (const st of ['ok', 'warn', 'bad']) assert.notEqual(vars[`tile-${kind}`], vars[st], `tokens.css: tile-${kind} is ${st}`);
    }
  }
  for (const theme of [...builtIn, ...t3, ...bundled]) {
    const r = resolve(theme);
    for (const role of ROLES.filter((x) => x.startsWith('tile-') && x !== 'tile-load')) {
      for (const st of ['ok', 'warn', 'bad']) {
        const d = dist(/** @type {any} */ (parse(r.roles[role])), /** @type {any} */ (parse(r.roles[st])));
        assert.ok(d >= 0.04, `${theme.id}: ${role} ${r.roles[role]} looks like ${st} ${r.roles[st]} (${d.toFixed(3)})`);
      }
    }
  }
});

test('the high-contrast theme reads at 7 : 1, its lines at 3 : 1', () => {
  const r = resolve(byId('candela-hc'));
  assert.ok(r.hc && r.dark);
  for (const p of r.pairs.filter((x) => ['text', 'text-2', 'text-3'].includes(x.fg))) assert.ok(p.ratio >= 7, `${p.fg} on ${p.bg}: ${p.ratio}`);
  assert.ok(r.pairs.some((p) => p.fg === 'line-strong' && p.ratio >= 3));
});

/** What a golden file keeps of a resolved theme. @param {ReturnType<typeof resolve>} r */
const goldenOf = (r) => ({
  name: r.name,
  dark: r.dark,
  palette: { colours: r.palette.all.length, neutral: r.palette.neutrals.length, families: Object.fromEntries(['red', 'orange', 'yellow', 'green', 'cyan', 'blue', 'purple', 'pink'].map((f) => [f, r.palette.chromatic.filter((g) => g.family === f).length])) },
  roles: Object.fromEntries(ROLES.map((role) => [role, `${r.roles[role]}  ← ${r.from[role]}`])),
  nudges: r.nudges.map((n) => `${n.role}: ${n.from.toFixed(2)} → ${n.to.toFixed(2)}${n.snapped ? ` (snapped to ${n.snapped})` : ''}`),
  lighting: r.lighting,
});

for (const id of ['dracula', 'catppuccin-mocha', 'github-light']) {
  test(`the worked example ${id} stays as it is`, () => {
    const got = goldenOf(resolve(byId(id)));
    const file = new URL(`${id}.json`, GOLDEN);
    if (process.env.UPDATE_GOLDEN) {
      mkdirSync(GOLDEN, { recursive: true });
      writeFileSync(file, `${JSON.stringify(got, null, 2)}\n`);
    }
    assert.deepEqual(got, JSON.parse(readFileSync(file, 'utf8')));
  });
}

test('the worked examples keep their colours', () => {
  /** role → [Dracula, Catppuccin Mocha, GitHub Light] */
  const table = {
    canvas: ['#282a36', '#1e1e2e', '#f6f8fa'],
    nav: ['#21222c', '#181825', '#f6f8fa'],
    'surface-1': ['#343746', '#28283d', '#ffffff'],
    'surface-3': ['#44475a', '#45475a', '#e5e8eb'],
    text: ['#f8f8f2', '#cdd6f4', '#1f2328'],
    'text-3': ['#98aae0', '#969ab5', '#59636e'],
    line: ['#44475a', '#45475a', '#d1d9e0'],
    focus: ['#7888bc', '#cba6f7', '#0969da'],
    accent: ['#ff79c6', '#cba6f7', '#0969da'],
    'on-accent': ['#0b0c17', '#11111b', '#ffffff'],
    'accent-text': ['#8be9fd', '#89b4fa', '#0969da'],
    ok: ['#50fa7b', '#a6e3a1', '#1a7f37'],
    warn: ['#ffb86c', '#fab387', '#9a6700'],
    bad: ['#ff7670', '#f38ba8', '#d1242f'],
    'tile-temperature': ['#ffafbe', '#ffaab9', '#953800'],
    'series-1': ['#ff79c6', '#cba6f7', '#0969da'],
  };
  ['dracula', 'catppuccin-mocha', 'github-light'].forEach((id, i) => {
    const r = resolve(byId(id));
    for (const [role, want] of Object.entries(table)) assert.equal(r.roles[role], want[i], `${id} ${role}`);
  });
  const dracula = resolve(byId('dracula'));
  assert.deepEqual(dracula.nudges.map((n) => n.role).sort(), ['bad', 'focus', 'on-accent', 'text-3']);
});

test('with the nudges off a theme keeps its colours, but status colours and text on the accent stay readable', () => {
  const theme = byId('dracula');
  const on = resolve(theme);
  const off = resolve(theme, { nudges: false });
  assert.equal(off.roles['text-3'], '#6272a4', 'Dracula’s own placeholder colour');
  assert.notEqual(on.roles['text-3'], off.roles['text-3']);
  for (const role of ['ok', 'warn', 'bad']) {
    assert.equal(off.roles[role], on.roles[role], role);
    for (const p of off.pairs.filter((x) => x.fg === role)) assert.ok(p.ratio >= 4.5, `${role} on ${p.bg}`);
  }
  const onAccent = off.pairs.find((p) => p.fg === 'on-accent');
  assert.ok(onAccent && onAccent.ratio >= 4.5);
  // The report still says what doesn't read.
  assert.ok(off.pairs.some((p) => p.fg === 'text-3' && p.ratio < p.target));
});

test('an accent from outside the theme (Windows’, the lighting’s) is made readable, with text on it', () => {
  for (const id of ['candela-light', 'candela-dark', 'dracula']) {
    for (const accent of ['#ffff00', '#0078d4', '#202020', '#ff00ff']) {
      const r = resolve(byId(id), { accent, accentFrom: 'Windows' });
      assert.equal(r.from.accent, 'Windows');
      assert.deepEqual(r.pairs.filter((p) => p.ratio < p.target), [], `${id} with ${accent}`);
      assert.equal(lch(/** @type {any} */ (parse(r.roles.accent))).h.toFixed(0), lch(/** @type {any} */ (parse(accent))).h.toFixed(0), 'the hue stays');
    }
  }
});

test('a theme’s accent is the one the service finds for the LEDs (crates/candela-daemon/src/themes/accent.rs)', () => {
  /** @type {{ id?: string, theme?: any, parts?: Record<string, string>, accent: string }[]} */
  const rows = JSON.parse(read('web/test/fixtures/theme-accents.json'));
  assert.ok(rows.length > builtIn.length + bundled.length + t3.length);
  for (const { id, theme = byId(String(id)), parts, accent } of rows) {
    const got = resolve({ ...theme, colors: { ...theme.colors, ...parts } }, { nudges: false }).roles.accent;
    // The service lays a see-through colour on a ground a little off the page's.
    const off = dist(/** @type {any} */ (parse(got)), /** @type {any} */ (parse(accent)));
    assert.ok(off < 0.015, `${id ?? theme.name}: ${got}, the service ${accent}`);
  }
});

test('Make my own: two colours give a whole theme that reads, in VS Code’s format, and comes back the same', () => {
  for (const [bg, accent] of [['#16161d', '#7aa2f7'], ['#fbf7f0', '#b5520c'], ['#000000', '#ffd400'], ['#ffffff', '#ffff00']]) {
    const theme = fromTwo('Mine', bg, accent);
    assert.equal(theme.colors['editor.background'], bg);
    const r = resolve(theme);
    assert.deepEqual(r.pairs.filter((p) => p.ratio < p.target), [], `${bg} + ${accent}`);
    // Saved and read again, it gives the same roles.
    const again = resolve({ ...theme, colors: { ...theme.colors } });
    assert.deepEqual(again.roles, r.roles);
  }
  assert.throws(() => fromTwo('x', 'nope', '#fff'));
});

test('Export for VS Code keeps the theme’s colours and Candela’s own keys, and adds the workbench keys', () => {
  const theme = { ...byId('dracula'), colors: { ...byId('dracula').colors, 'candela.stage.background': '#101016' } };
  const file = toVsCode(theme);
  assert.equal(file.$schema, 'vscode://schemas/color-theme');
  assert.equal(file.type, 'dark');
  assert.equal(file.colors['candela.stage.background'], '#101016');
  assert.equal(file.colors['editor.background'], '#282a36');
  for (const v of Object.values(file.colors)) assert.match(v, /^#[0-9a-f]{6}([0-9a-f]{2})?$/);
  assert.ok(file.tokenColors.length > 5 && file.tokenColors.every((t) => /^#[0-9a-f]{6}$/.test(t.settings.foreground)));
  // The exported file, read again with the palette it carries, resolves to the same roles.
  assert.deepEqual(resolve({ ...file, palette: file.candela.palette }).roles, resolve(theme).roles);
  // Light themes whose cards are white keep that through the round trip.
  const light = byId('candela-light');
  assert.deepEqual(resolve({ ...toVsCode(light), palette: undefined }).roles.canvas, resolve(light).roles.canvas);
  assert.ok(Object.keys(workbench(resolve(light))).length > 40);
});

test('the palette is harvested and sorted, and Lighting from the theme gives bright LEDs', () => {
  const p = harvest({ colors: { a: '#ff0000', b: '#fe0101', c: '#00000020', d: '#808080' }, tokenColors: [{ scope: 'x', settings: { foreground: '#00ff00' } }] });
  assert.equal(p.all.length, 3, 'near duplicates merge, translucent colours are left out');
  assert.equal(p.neutrals.length, 1);
  assert.ok(p.all.find((g) => g.hex === '#00ff00')?.syntax);
  const leds = resolve(byId('github-light')).lighting;
  assert.ok(leds.length >= 6);
  for (const led of leds) {
    const c = /** @type {any} */ (parse(led));
    assert.ok(Math.max(c.r, c.g, c.b) > 0.99, `${led} is at full brightness`);
  }
});

test('the service keeps exactly the colour keys the engine reads and writes (keys.txt)', () => {
  const listed = read('crates/candela-daemon/src/themes/keys.txt').split('\n').map((l) => l.trim()).filter((l) => l && !l.startsWith('#'));
  const vsCode = new Set([
    ...Object.values(MAP).flat(),
    ...SERIES_KEYS,
    ...['candela-dark', 'candela-light', 'candela-hc'].flatMap((id) => Object.keys(workbench(resolve(byId(id))))),
  ]);
  const own = ROLES.map(ownKey);
  assert.equal(new Set(listed).size, listed.length, 'keys.txt lists a key twice');
  assert.deepEqual(listed.filter((k) => !k.startsWith('candela.')), [...vsCode].sort(), 'the VS Code keys, sorted');
  assert.deepEqual(listed.filter((k) => k.startsWith('candela.')), own, 'Candela’s own keys, in the order of ROLES');
});

test('an accent from outside takes the place of every theme’s own, T3 Code’s included', () => {
  const pink = '#ff3b8d';
  /** The hue apart, in degrees. @param {string} x @param {string} y */
  const apart = (x, y) => { const d = Math.abs(lch(parse(x)).h - lch(parse(y)).h) % 360; return Math.min(d, 360 - d); };
  for (const theme of [...builtIn, ...t3]) {
    const r = resolve(theme, { accent: pink, accentFrom: 'your lighting' });
    assert.equal(r.from.accent, 'your lighting', theme.id);
    for (const role of ['accent', 'accent-text', 'focus', 'stage-selection']) assert.ok(apart(r.roles[role], pink) < 12, `${theme.id}: ${role} is ${r.roles[role]}`);
    const on = r.pairs.find((p) => p.fg === 'on-accent');
    assert.ok(!on || on.ratio >= 4.5, `${theme.id}: the text on the accent reads`);
    // The theme's other colours stay.
    assert.equal(r.roles.canvas, resolve(theme).roles.canvas);
  }
});

// "By time" and "System" swap the two themes: a group's colour (a chart's line, a
// device's tag) keeps its hue, so the violet group stays violet in the evening.
test('Candela Light and Dark give each chart line and device tag the same hue', () => {
  const css = read('web/css/tokens.css');
  const light = block(css, ':root, [data-theme="light"] {');
  for (const opener of ['[data-theme="dark"] {', '  :root:not([data-theme="light"]) {']) {
    const dark = block(css, opener);
    for (const role of [...Array.from({ length: 8 }, (_, i) => `series-${i + 1}`), ...Array.from({ length: 6 }, (_, i) => `tag-${i + 1}`)]) {
      const a = lch(parse(light[role])).h, b = lch(parse(dark[role])).h;
      const turn = Math.abs(((a - b + 540) % 360) - 180);
      assert.ok(turn <= 25, `${opener} ${role}: light ${light[role]} (${Math.round(a)}°), dark ${dark[role]} (${Math.round(b)}°)`);
    }
  }
});

test('on any background OK, warning and bad stay apart, and a moved background is listed', () => {
  const close = [];
  for (let r = 0; r < 8; r++) for (let g = 0; g < 8; g++) for (let b = 0; b < 8; b++) {
    const bg = `#${[r, g, b].map((x) => (x * 36).toString(16).padStart(2, '0')).join('')}`;
    const x = resolve(fromTwo('Mine', bg, '#3b82f6'));
    if (statesApart(x) < STATES_APART) close.push(`${bg}: ${x.roles.ok} ${x.roles.warn} ${x.roles.bad}`);
  }
  assert.deepEqual(close, []);
  // A slate blue in the middle: the three were nearly the same white.
  // "Make my own" keeps the moved background in the theme it writes.
  assert.notEqual(fromTwo('Mine', '#5b7083', '#3b82f6').colors['editor.background'], '#5b7083');
  const slate = resolve({ name: 'Slate', type: 'dark', colors: { 'editor.background': '#5b7083' } });
  assert.ok(statesApart(slate) >= STATES_APART);
  assert.notEqual(slate.roles.canvas, '#5b7083');
  assert.ok(slate.pairs.some((p) => p.moved === 'canvas' && p.was !== undefined), 'the contrast report lists the moved background');
  assert.match(slate.from.canvas, /moved so that the status colours differ/);
  // A background with room keeps its colour.
  assert.ok(!resolve(fromTwo('Mine', '#1e1e1e', '#3b82f6')).pairs.some((p) => p.moved));
});
