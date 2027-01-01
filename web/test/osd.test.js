import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  anchorFor, EDGE_GAP, offsetFor, changedKey, fpsSourceText, frameRateText, hasProgram, isLinked, ITEM_PRESETS, LayerFocus, layerPosition, layerZoom,
  layerSummary, metricEntry, moveItem, newLayerId, osdStatusText, packEntry, presetShown, resolvedStyle, ruleText, usesFrameTimes, monitorOf, monitorWord, withPreset,
} from '../js/lib/osd.js';

const CATALOG = [
  { id: 'fps', group: 'FPS', name: 'Frame rate', unit: '' },
  { id: 'frame_time', group: 'FPS', name: 'Frame time', unit: 'ms' },
  { id: 'gpu_temp', group: 'GPU', name: 'GPU temperature', unit: '°C' },
  { id: 'gpu_load', group: 'GPU', name: 'GPU load', unit: '%' },
  { id: 'gpu_vram', group: 'GPU', name: 'VRAM used', unit: 'GB' },
  { id: 'cpu_temp', group: 'CPU', name: 'CPU temperature', unit: '°C' },
];

test('the entries of a metrics layer: built-ins, signals, their own looks, and entries of a newer version', () => {
  assert.equal(metricEntry('fps', CATALOG).kind, 'builtin');
  assert.deepEqual(metricEntry({ signal: 'wt.speed', label: 'Speed', unit: 'km/h', decimals: 0 }, CATALOG),
    { kind: 'signal', signal: 'wt.speed', label: 'Speed', unit: 'km/h', decimals: 0 });
  const styled = metricEntry({ metric: 'gpu_temp', label: 'RTX 5090', style: { value_color: '#ffffff' }, rules: [{ op: '>', value: 80 }] }, CATALOG);
  assert.equal(styled.kind, 'builtin');
  assert.equal(styled.kind === 'builtin' && styled.label, 'RTX 5090');
  assert.equal(metricEntry('warp_drive', CATALOG).kind, 'other');
  assert.equal(metricEntry({ metric: 'warp_drive' }, CATALOG).kind, 'other');
  assert.equal(metricEntry({ chart: 'fps' }, CATALOG).kind, 'other');
  assert.equal(metricEntry({ metric: 'fps', signal: 'x' }, CATALOG).kind, 'other');
  // Written back as the service stores them.
  assert.equal(packEntry(metricEntry({ metric: 'fps' }, CATALOG)), 'fps');
  assert.deepEqual(packEntry(styled), { metric: 'gpu_temp', label: 'RTX 5090', style: { value_color: '#ffffff' }, rules: [{ op: '>', value: 80 }] });
  assert.deepEqual(packEntry({ kind: 'signal', signal: 'x', label: '', style: { value_color: null }, rules: [] }), { signal: 'x' });
  assert.deepEqual(packEntry({ kind: 'other', raw: 7 }), 7);
  assert.ok(isLinked(undefined) && isLinked({}) && isLinked({ bold: null }));
  assert.ok(!isLinked({ bold: false }));
  assert.deepEqual(moveItem(['a', 'b', 'c'], 0, 2), ['b', 'c', 'a']);
  assert.deepEqual(moveItem(['a', 'b', 'c'], 2, 0), ['c', 'a', 'b']);
  assert.deepEqual(moveItem(['a', 'b'], 5, 0), ['a', 'b']);
});

test('styles: the text style, the item’s own, then the first rule that holds', () => {
  const base = { label_color: '#aaaaaa', value_color: '#eeeeee', bold: false };
  const rules = [{ op: '>', value: 1000, style: { value_color: '#ff0000', bold: true } }, { op: '>', value: 500, style: { value_color: '#ffff00' } }];
  assert.equal(resolvedStyle(base, { value_color: '#ffffff' }, rules, 200).value_color, '#ffffff');
  assert.deepEqual(resolvedStyle(base, { value_color: '#ffffff' }, rules, 1200), { label_color: '#aaaaaa', value_color: '#ff0000', bold: true });
  assert.equal(resolvedStyle(base, {}, rules, 700).value_color, '#ffff00');
  assert.equal(resolvedStyle(base, { value_color: null }, rules, undefined).value_color, '#eeeeee', 'no value: no rule');
  assert.equal(resolvedStyle(base, {}, [{ op: '<=', value: 5 }], 5).value_color, '#eeeeee', 'a rule without a style changes nothing');
  assert.equal(ruleText(rules[0], 'km/h'), 'Above 1000 km/h: value #ff0000, bold');
  assert.equal(ruleText({ op: '!=', value: 0 }), 'Not 0: no change');
});

test('layers sit where the overlay puts them', () => {
  const screen = { width: 1920, height: 1080 };
  const size = { width: 200, height: 100 };
  assert.deepEqual(layerPosition('top_left', [16, 16], size, screen), { x: 16, y: 16 });
  assert.deepEqual(layerPosition('bottom_right', [10, 20], size, screen), { x: 1710, y: 960 });
  assert.deepEqual(layerPosition('top', [-60, 16], size, screen), { x: 800, y: 16 });
  assert.deepEqual(layerPosition('center', [0, 0], size, screen), { x: 860, y: 490 });
  assert.deepEqual(layerPosition('center', [-5000, 5000], size, screen), { x: 0, y: 980 }, 'kept on the screen');
  assert.deepEqual(layerPosition('nowhere', [5, 5], size, screen), { x: 5, y: 5 }, 'an unknown anchor is the top left');
  // Dropped somewhere: the anchor of that third, and the offset that keeps it there.
  for (const [x, y] of [[16, 16], [1700, 950], [860, 30], [40, 500], [900, 480]]) {
    const { anchor, offset } = anchorFor(x, y, size, screen);
    assert.deepEqual(layerPosition(anchor, offset, size, screen), { x, y }, `${x},${y} → ${anchor}`);
  }
  assert.equal(anchorFor(1700, 950, size, screen).anchor, 'bottom_right');
  assert.deepEqual(anchorFor(1700, 950, size, screen).offset, [20, 30]);
  assert.equal(anchorFor(860, 30, size, screen).anchor, 'top');
});

test('a new point puts the middle in the middle and keeps the gap at an edge', () => {
  // From the top left with 16, 16 to each of the nine points.
  const want = {
    top_left: [16, 16], top: [0, 16], top_right: [16, 16],
    left: [16, 0], center: [0, 0], right: [16, 0],
    bottom_left: [16, 16], bottom: [0, 16], bottom_right: [16, 16],
  };
  for (const [to, offset] of Object.entries(want)) assert.deepEqual(offsetFor('top_left', to, [16, 16]), offset, to);
  // After the centre a corner gets the usual gap, not the very corner.
  assert.deepEqual(offsetFor('center', 'bottom_right', [0, 0]), [EDGE_GAP, EDGE_GAP]);
  // Through the middle row from left to right: the gap stays as it was set.
  assert.deepEqual(offsetFor('left', 'center', [30, 0]), [0, 0]);
  assert.deepEqual(offsetFor('left', 'right', [30, 0]), [30, 0]);
  assert.deepEqual(offsetFor('top_right', 'top', [24, 40]), [0, 40]);
  assert.deepEqual(offsetFor('top', 'top_left', [0, 40]), [EDGE_GAP, 40]);
  assert.deepEqual(offsetFor('nowhere', 'top', undefined), [0, 0]);
});

test('layers in words, new ids and program lists', () => {
  assert.equal(layerSummary({ kind: 'metrics', metrics: ['fps', 'gpu_temp'], anchor: 'top_right' }), '2 items · Top right');
  assert.equal(layerSummary({ kind: 'now_playing', show: 'on_change', seconds: 6, anchor: 'bottom_left' }), '6 s per song · Bottom left');
  assert.equal(layerSummary({ kind: 'volume', show: 'on_change', seconds: 2, anchor: 'bottom' }), '2 s per change · Bottom');
  assert.equal(layerSummary({ kind: 'notifications', anchor: 'top_right' }), 'Candela’s alerts · Top right');
  assert.equal(layerSummary({ kind: 'notifications', alerts: true, windows: 'held_back', anchor: 'top_right' }), 'Candela’s alerts and Windows’ notifications · Top right');
  assert.equal(layerSummary({ kind: 'notifications', alerts: false, windows: 'all', anchor: 'top_right' }), 'Windows’ notifications · Top right');
  assert.equal(layerSummary({ kind: 'notifications', alerts: false, windows: 'none', anchor: 'top_right' }), 'Nothing · Top right');
  assert.equal(layerSummary({ kind: 'hologram' }), 'From a newer Candela · Top left');
  assert.equal(newLayerId([{ id: 'main' }], 'layer'), 'layer');
  assert.equal(newLayerId([{ id: 'layer' }, { id: 'layer-2' }], 'layer'), 'layer-3');
  assert.ok(hasProgram(['CS2.exe'], 'cs2'));
  assert.ok(hasProgram(['cs2'], ' cs2.EXE '));
  assert.ok(!hasProgram(['cs2.exe'], ''));
  assert.ok(!hasProgram(['cs2.exe'], 'cs.exe'));
});

test('status and frame rate in words', () => {
  assert.deepEqual(osdStatusText({ shown: true, running: true }, { enabled: true }), { text: 'On screen', kind: 'ok' });
  assert.deepEqual(osdStatusText({ hidden_by_hotkey: true, hotkey: 'Ctrl+Shift+O' }, { enabled: true }), { text: 'Hidden: press Ctrl+Shift+O to show it', kind: '' });
  assert.deepEqual(osdStatusText({ waiting: true }, { enabled: true, show_on: 'fullscreen' }), { text: 'Waiting for a fullscreen window', kind: '' });
  assert.equal(osdStatusText({ waiting: true }, { enabled: true, show_on: 'listed' }).text, 'Waiting for a program it is named for');
  assert.equal(osdStatusText({ waiting: true }, { enabled: true, show_on: 'all' }).text, 'Not over the window in front');
  assert.deepEqual(osdStatusText({ preview_s: 3.2 }, { enabled: false }), { text: 'Preview: 4 s', kind: 'ok' });
  assert.deepEqual(osdStatusText({}, { enabled: false }), { text: 'Off', kind: '' });
  assert.equal(osdStatusText({ error: 'no window' }, { enabled: true }).kind, 'bad');
  assert.equal(frameRateText({ fps: 143.6, process: 'cs2.exe', source: 'rtss' }).text, '144 fps in cs2.exe, from RivaTuner Statistics Server');
  assert.equal(frameRateText({ fps: 60, process: 'game.exe', source: 'etw' }).text, '60 fps in game.exe, from Windows’ graphics events');
  assert.equal(frameRateText({ measuring: true }).text, 'Nothing presenting in front');
  const lows = { low_1: 47.6, low_01: 31.2, frames: 600 };
  assert.equal(frameRateText({ fps: 60, process: 'game.exe', source: 'etw', lows }).text, '60 fps (1% low 48, 0.1% low 31) in game.exe, from Windows’ graphics events');
  assert.equal(frameRateText({ fps: 60, lows: { low_1: 47.6 } }).text, '60 fps');
  assert.equal(frameRateText({ fps: 60, lows: null }).text, '60 fps');
  assert.equal(frameRateText({ problem: 'needs RTSS or admin rights' }).kind, 'warn');
  assert.equal(fpsSourceText({ rtss: true }).text, 'RivaTuner Statistics Server');
  assert.equal(fpsSourceText({ etw: 'denied' }).kind, 'warn');
  // With the rights Candela counts itself, also while RTSS runs; RTSS only stands in.
  assert.equal(fpsSourceText({ rtss: true, etw: 'running' }).text, 'Windows’ graphics events');
  assert.equal(fpsSourceText({ rtss: true, etw: 'denied' }).text, 'RivaTuner Statistics Server');
  assert.deepEqual(fpsSourceText({ rtss: true, etw: 'refused' }), { text: 'A game’s anti-cheat may refuse it', kind: 'warn' });
  assert.equal(frameRateText({ measuring: true, rtss: true, not_in_rtss: true }).text, 'RTSS doesn’t measure the program in front');
});

test('layers that need each frame’s time', () => {
  assert.equal(usesFrameTimes([{ metrics: ['fps', 'frame_time', 'gpu_temp'] }]), false);
  assert.equal(usesFrameTimes([{ metrics: ['fps'] }, { metrics: [{ metric: 'frame_graph', label: 'Frames' }] }]), true);
  assert.equal(usesFrameTimes([{ metrics: ['fps_low_01'] }]), true);
  assert.equal(usesFrameTimes([{ metrics: [{ signal: 'game.fps_low_1' }] }]), true);
  assert.equal(usesFrameTimes([{ metrics: [{ signal: 'game.fps' }] }]), false);
  assert.equal(usesFrameTimes([{ kind: 'volume' }, null, 'fps_low_1', { metrics: 'fps_low_1' }]), false);
  assert.equal(usesFrameTimes(undefined), false);
});

test('layers and groups show over the programs they name', async () => {
  const { layerShowsFor, placeables, ruleHolds, namedPrograms, whenText, groupSummary } = await import('../js/lib/osd.js');
  assert.equal(ruleHolds('only', ['acc.exe'], 'ACC'), true);
  assert.equal(ruleHolds('only', ['acc.exe'], null), false);
  assert.equal(ruleHolds('except', ['acc.exe'], 'acc.exe'), false);
  assert.equal(ruleHolds('always', [], null), true);
  assert.equal(ruleHolds('games', [], 'acc.exe'), true);
  assert.equal(ruleHolds('games', [], ''), false, 'any other program is no game');
  assert.equal(ruleHolds('games', [], null), false);
  const settings = {
    groups: [{ id: 'race', name: 'Racing', when: 'only', programs: ['acc.exe'], anchor: 'top_right', direction: 'down' }],
    layers: [
      { id: 'free', kind: 'metrics', enabled: true },
      { id: 'a', kind: 'metrics', enabled: true, group: 'race' },
      { id: 'b', kind: 'volume', enabled: true, group: 'race', when: 'always' },
      { id: 'cs', kind: 'metrics', enabled: true, when: 'only', programs: ['cs2.exe'] },
    ],
  };
  const shows = (p) => settings.layers.filter((l) => layerShowsFor(settings, l, p)).map((l) => l.id);
  assert.deepEqual(shows(undefined), ['free', 'a', 'b', 'cs']);
  assert.deepEqual(shows('acc.exe'), ['free', 'a', 'b']);
  assert.deepEqual(shows('cs2'), ['free', 'b', 'cs']);
  assert.deepEqual(shows(''), ['free', 'b']);
  // The group where its first layer is, with its layers.
  const all = placeables(settings, undefined);
  assert.deepEqual(all.map((p) => p.key), ['free', 'group:race', 'cs']);
  assert.deepEqual(all[1].members.map((m) => m.id), ['a', 'b']);
  assert.deepEqual(placeables(settings, 'cs2.exe').map((p) => [p.key, p.members.length]), [['free', 1], ['group:race', 1], ['cs', 1]]);
  // An empty group is still placed.
  const empty = placeables({ groups: [{ id: 'g' }], layers: [] }, undefined);
  assert.deepEqual(empty.map((p) => [p.key, p.members.length]), [['group:g', 0]]);
  assert.deepEqual(namedPrograms({ ...settings, allow: ['ACC'] }), ['acc.exe', 'cs2.exe']);
  const games = [{ process: 'acc.exe', name: 'Assetto Corsa Competizione' }];
  assert.equal(whenText('only', ['acc.exe'], games), 'Only in Assetto Corsa Competizione');
  assert.equal(whenText('except', ['x.exe', 'y.exe'], games), 'Not in x.exe and 1 more');
  assert.equal(whenText('only', [], games), 'No program yet');
  assert.equal(whenText('group', [], games, settings.groups[0]), 'Like its group: only in Assetto Corsa Competizione');
  assert.equal(whenText('group', [], games), 'Every program');
  assert.equal(whenText('games', [], games), 'Fullscreen and games');
  assert.equal(whenText('games', ['acc.exe'], games), 'Fullscreen and games', 'programs left from another choice don’t count');
  assert.equal(whenText('group', [], games, { when: 'games' }), 'Like its group: fullscreen and games');
  assert.equal(groupSummary(settings.groups[0], settings.layers), '2 layers · Under each other · Top right');
});

test('a group picture says where its layers are; backgrounds read old and new layers', async () => {
  const { parseParts, backgroundOf, presetOf, BACKGROUNDS, groupIdOf, groupKey, newGroup } = await import('../js/lib/osd.js');
  assert.deepEqual(parseParts('main 0 0 120 40;b 0 46 120 30'), [
    { id: 'main', x: 0, y: 0, width: 120, height: 40 }, { id: 'b', x: 0, y: 46, width: 120, height: 30 }]);
  assert.deepEqual(parseParts(''), []);
  assert.deepEqual(parseParts(null), []);
  assert.deepEqual(parseParts('bad;x 1 2 3'), []);
  assert.equal(presetOf(backgroundOf({ plate: false })), 'bare');
  assert.equal(presetOf(backgroundOf({})), 'plate');
  assert.equal(presetOf(backgroundOf({ background: { ...BACKGROUNDS.glass } })), 'glass');
  assert.equal(presetOf({ ...BACKGROUNDS.plate, radius: 3 }), '');
  assert.equal(groupIdOf(groupKey('hud')), 'hud');
  assert.equal(groupIdOf('main'), null);
  const g = newGroup('g1', 'Group 1');
  assert.equal(g.when, 'always');
  // A plate for each item that takes the group's background (new layers in it do).
  assert.equal(g.background.plate, true);
  assert.equal(g.plates, 'each');
  assert.equal(g.parent, '');
  const sub = newGroup('g2', 'Game 1', 'g1');
  assert.deepEqual([sub.parent, sub.when, sub.arrange_from, sub.background_from], ['g1', 'group', 'group', 'group']);
});

test('something new goes to a corner where nothing that is on sits', async () => {
  const { freeCorner } = await import('../js/lib/osd.js');
  const right = { anchor: 'top_right', offset: [16, 16] };
  const at = (/** @type {string} */ id, /** @type {string} */ anchor, more = {}) => ({ id, anchor, enabled: true, ...more });
  assert.deepEqual(freeCorner({}), right);
  assert.deepEqual(freeCorner({ layers: [at('main', 'top_left'), at('volume', 'bottom')] }), right);
  assert.deepEqual(freeCorner({ layers: [at('notifications', 'top_right')] }), { anchor: 'top_left', offset: [16, 16] });
  // Above the taskbar at the bottom; bottom right last (Windows' notifications come there).
  const hud = at('hud', 'top_right');
  assert.deepEqual(freeCorner({ groups: [hud], layers: [{ id: 'main' }] }), { anchor: 'bottom_left', offset: [16, 64] });
  const three = [at('main', 'top_left'), at('song', 'bottom_left')];
  assert.deepEqual(freeCorner({ groups: [hud], layers: three }), { anchor: 'bottom_right', offset: [16, 64] });
  assert.deepEqual(freeCorner({ groups: [hud], layers: [...three, at('clock', 'bottom_right')] }), right, 'nowhere free');
  // What is off isn't in the way, nor what a group places elsewhere.
  assert.deepEqual(freeCorner({ groups: [at('a', 'top_right', { enabled: false })], layers: [at('b', 'top_right', { enabled: false })] }), right);
  const inside = { groups: [at('left', 'top_left'), at('sub', 'top_right', { parent: 'left' })], layers: [at('main', 'top_right', { group: 'sub' })] };
  assert.deepEqual(freeCorner(inside), right);
});

test('groups in a group: their order, what shows, the look they take, and moving them', async () => {
  const { placeables, groupItems, groupLook, groupRule, groupSummary, layerShowsFor, mainGroupOf, parentOf, reorderGroup, subgroupsOf, layersIn } = await import('../js/lib/osd.js');
  const settings = {
    groups: [
      { id: 'left', name: 'Left', gap: 8, direction: 'down', align: 'start', plates: 'each', background: { plate: true, padding: 6 }, when: 'always', programs: [], anchor: 'top_left' },
      { id: 'perf', name: 'Performance', parent: 'left', when: 'group', arrange_from: 'group', background_from: 'group', gap: 40 },
      { id: 'g1', name: 'Game 1', parent: 'left', when: 'only', programs: ['acc.exe'], arrange_from: 'own', gap: 2, direction: 'right', background_from: 'own', background: { plate: false }, plates: 'each' },
      { id: 'g2', name: 'Game 2', parent: 'left', when: 'only', programs: ['cs2.exe'] },
      { id: 'empty', name: 'Empty', parent: 'left' },
    ],
    layers: [
      { id: 'free', kind: 'metrics', enabled: true },
      { id: 'fps', kind: 'metrics', enabled: true, group: 'perf' },
      { id: 'temps', kind: 'metrics', enabled: true, group: 'perf' },
      { id: 'clock', kind: 'metrics', enabled: true, group: 'left' },
      { id: 'laps', kind: 'metrics', enabled: true, group: 'g1' },
      { id: 'kills', kind: 'metrics', enabled: true, group: 'g2' },
    ],
  };
  const byId = (id) => settings.groups.find((g) => g.id === id);
  assert.equal(parentOf(settings, byId('perf'))?.id, 'left');
  assert.equal(parentOf(settings, byId('left')), null);
  assert.equal(mainGroupOf(settings, settings.layers[4])?.id, 'left');
  assert.deepEqual(subgroupsOf(settings, byId('left')).map((g) => g.id), ['perf', 'g1', 'g2', 'empty']);
  assert.deepEqual(layersIn(settings, byId('left')).map((l) => l.id), ['fps', 'temps', 'clock', 'laps', 'kills']);
  // Its items: a sub-group where its first layer lies, an empty one last.
  assert.deepEqual(groupItems(settings, byId('left')).map((it) => (it.kind === 'group' ? `group:${it.item.id}` : it.item.id)), ['group:perf', 'clock', 'group:g1', 'group:g2', 'group:empty']);
  // One picture on the screen: the main group, with every layer it holds.
  const all = placeables(settings, undefined);
  assert.deepEqual(all.map((p) => [p.key, p.members.length]), [['free', 1], ['group:left', 5]]);
  // As over a game: a sub-group's own rule, else the main group's.
  assert.deepEqual(placeables(settings, 'cs2.exe')[1].members.map((m) => m.id), ['fps', 'temps', 'clock', 'kills']);
  assert.equal(layerShowsFor(settings, settings.layers[1], 'acc.exe'), true);
  assert.deepEqual(groupRule(settings, byId('perf')), { when: 'always', programs: [] });
  assert.deepEqual(groupRule(settings, byId('g1')), { when: 'only', programs: ['acc.exe'] });
  // A sub-group that is off: its layers aren't in the picture.
  const off = { ...settings, groups: settings.groups.map((g) => (g.id === 'g2' ? { ...g, enabled: false } : g)) };
  assert.deepEqual(placeables(off, undefined)[1].members.map((m) => m.id), ['fps', 'temps', 'clock', 'laps']);
  // The look: the main group's gap and background, or its own.
  const perf = groupLook(settings, byId('perf'));
  assert.deepEqual([perf.gap, perf.direction, perf.background.plate, perf.shared], [8, 'down', true, true]);
  const g1 = groupLook(settings, byId('g1'));
  assert.deepEqual([g1.gap, g1.direction, g1.background.plate, g1.shared], [2, 'right', false, false]);
  // Same width: missing reads as off; a sub-group on the group's layout takes the main group's.
  assert.equal(perf.fill, false);
  const filled = { ...settings, groups: settings.groups.map((g) => (g.id === 'left' ? { ...g, fill: true } : g)) };
  assert.deepEqual([groupLook(filled, byId('perf')).fill, groupLook(filled, byId('g1')).fill], [true, false]);
  const { newGroup } = await import('../js/lib/osd.js');
  assert.equal(newGroup('n', 'New').fill, true, 'on for a new group');
  // Reordered: game 1 before the clock; the main group's layers stay together where they were.
  const order = ['group:perf', 'group:g1', 'clock', 'group:g2'];
  assert.deepEqual(reorderGroup(settings, 'left', order).map((l) => l.id), ['free', 'fps', 'temps', 'laps', 'clock', 'kills']);
  assert.equal(groupSummary(byId('left'), settings.layers, settings.groups), '5 layers · 4 groups · Under each other · Top left');
  assert.equal(groupSummary(byId('perf'), settings.layers, settings.groups), '2 layers · Under each other');
});

test('“Layer” zoom: the selected layer at most 60 % of the stage, never past twice real size, never below the whole screen', () => {
  const stage = { width: 1000, height: 600 };
  // A small layer: twice real size at most.
  assert.equal(layerZoom({ width: 200, height: 100 }, stage, 0.3, 1), 2);
  // A wide one: 60 % of the stage's width.
  assert.ok(Math.abs(layerZoom({ width: 1200, height: 100 }, stage, 0.3, 1) - 0.5) < 1e-9);
  // Bigger than the screen fits: the whole screen.
  assert.equal(layerZoom({ width: 4000, height: 2000 }, stage, 0.3, 1), 0.3);
  // On a high-DPI screen "real" is smaller, and so is the most.
  assert.equal(layerZoom({ width: 100, height: 50 }, stage, 0.2, 0.5), 1);
});

test('LayerFocus: the zoom to the selection lands once, when its picture is ready; a move of the user’s wins until something is chosen again', () => {
  const f = new LayerFocus(true);
  f.chose('a');
  assert.equal(f.take('a', false), false, 'not before the picture is there');
  assert.equal(f.take('b', true), false, 'only for what is selected');
  assert.equal(f.take('a', true), true);
  assert.equal(f.take('a', true), false, 'once');
  // The data changes underneath (another client saves): the same selection is not zoomed to again.
  f.seen('a');
  assert.equal(f.take('a', true), false);
  // The stage resized while the view was where the zoom put it: zoomed to again.
  f.resized('a');
  assert.equal(f.take('a', true), true);
  // The user zooms or looks around: that wins, also over a resize and the polls.
  f.moved('a');
  f.resized('a');
  f.seen('a');
  assert.equal(f.take('a', true), false);
  // The selection changed under the page (another client removed the layer, the group around it): zoomed to.
  f.seen('group:g');
  assert.equal(f.take('group:g', true), true);
  // Nothing selected: nothing waits.
  f.seen('');
  assert.equal(f.want, '');
  // A user's move before the picture came cancels the zoom that waited.
  f.chose('b');
  f.moved('b');
  assert.equal(f.take('b', true), false);
});

test('LayerFocus in “Fit”: nothing is zoomed to; switching to “Layer” zooms to the selection', () => {
  const f = new LayerFocus(false);
  f.chose('a');
  f.seen('b');
  assert.equal(f.take('a', true), false);
  assert.equal(f.take('b', true), false);
  f.setMode(true, 'b');
  assert.equal(f.take('b', true), true);
  f.setMode(false, 'b');
  f.resized('b');
  assert.equal(f.take('b', true), false);
});

test('a monitor is found by its lasting id or by its number, and has a short name while it isn’t connected', () => {
  const [one, two] = [{ id: '\\\\?\\DISPLAY#DELA0F8#5&1b2c#{e6f0}', device: '\\\\.\\DISPLAY1' }, { id: '\\\\?\\DISPLAY#GSM1234#7&2#{e6f0}', device: '\\\\.\\DISPLAY2' }];
  assert.equal(monitorOf(two.id, [one, two]), two);
  assert.equal(monitorOf('\\\\.\\DISPLAY2', [one, two]), two, 'as older settings have it');
  assert.equal(monitorOf('foreground', [one, two]), undefined);
  assert.equal(monitorOf('', [one, two]), undefined);
  assert.equal(monitorWord(one.id), 'DELA0F8');
  assert.equal(monitorWord('\\\\.\\DISPLAY3'), 'DISPLAY3');
  assert.equal(monitorWord('something'), 'something');
});

test('ready-made lists: what the service knows, an item’s own look kept, the place and the background untouched', () => {
  const by = (/** @type {string} */ id) => /** @type {(typeof ITEM_PRESETS)[number]} */ (ITEM_PRESETS.find((p) => p.id === id));
  const hot = { metric: 'gpu_temp', label: 'RTX', rules: [{ op: '>', value: 80, style: { value_color: '#ff0000' } }] };
  const l = { id: 'main', anchor: 'top_right', scale: 1.5, background: { plate: false }, metrics: ['cpu_temp', hot, { signal: 'wt.speed' }] };
  const line = withPreset(l, by('line'), CATALOG);
  // The CPU load and the RAM aren't in this catalogue.
  assert.deepEqual(line, { ...l, line: true, metrics: ['fps', hot, 'gpu_load', 'cpu_temp'] });
  assert.equal(presetShown(line, CATALOG), 'line');
  assert.equal(presetShown({ ...line, line: false }, CATALOG), '', 'the same items under each other are not the line');
  assert.equal(presetShown(l, CATALOG), '');
  assert.equal(presetShown({ metrics: [] }, CATALOG), '');
  assert.equal(presetShown({ metrics: ['fps'] }, CATALOG), 'fps', 'a layer of a service without the line');
  assert.deepEqual(l.metrics.length, 3, 'the layer itself is not changed');
});

test('what changed between two settings, to select it after an undo', () => {
  const a = { layers: [{ id: 'main', x: 1 }, { id: 'song', x: 1 }], groups: [{ id: 'hud', gap: 6 }] };
  assert.equal(changedKey(a, a), '');
  assert.equal(changedKey(a, { ...a, layers: [a.layers[0], { id: 'song', x: 2 }] }), 'song');
  assert.equal(changedKey(a, { ...a, groups: [{ id: 'hud', gap: 8 }] }), 'group:hud');
  // One that came back is it, though others changed too; one that went leaves nothing to select.
  assert.equal(changedKey({ ...a, layers: [{ id: 'main', x: 9 }] }, a), 'song');
  assert.equal(changedKey(a, { ...a, layers: [a.layers[0]] }), '');
});
