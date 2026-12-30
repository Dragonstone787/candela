// The ready-made reactions to a game's events (lib/game-library.js): the looks
// and packs, War Thunder's Recommended pack against the service's defaults, the
// fallback by meaning for any other game, and the changes a pack and a row make
// to a profile's reactions; and the reactions in groups, one per game, as
// Lighting › Effects lists them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  applyPack, countOn, eventText, firstReactions, FOLD_AT, GAME_PACKS, gameLayers, gameRows, gameSummary, groupKeyOf, groupReactions, isLook, lookFor, lookOf, LOOKS,
  looksFor, MAX_HZ, meaning, orderEvents, PACKS, packOf, reactionOf, setLook, setOn, setTints, shownReaction, switchGame, tintsOn, undoGame, undoTints,
} from '../js/lib/game-library.js';
import { eventWords } from '../js/lib/effect-words.js';

/** War Thunder's events as `GET /api/games` lists them (its own order). */
const WT_EVENTS = ['kill', 'hit', 'hit_taken', 'fire', 'destroyed', 'achievement', 'crew_lost', 'low_fuel', 'mission_success', 'mission_fail', 'match_start', 'match_end', 'overspeed', 'overg']
  .map((n) => ({ name: `wt.${n}`, description: n, ...(['overspeed', 'overg', 'low_fuel'].includes(n) ? { state: `wt.${n}` } : {}) }));

/**
 * The service's War Thunder reactions as `GET /api/scene` gives them
 * (crates/candela-core/src/scene.rs, war_thunder_reactions()), in its order.
 */
const SERVICE_WT = [
  { enabled: true, event: 'wt.kill', effect: { type: 'ripple', color: '#ffbe00', duration_ms: 1600, width: 0.15, origin: null }, devices: null, scale_by_value: false },
  { enabled: true, event: 'wt.hit', effect: { type: 'flash', color: '#ffe18c', duration_ms: 700 }, devices: null, scale_by_value: false },
  { enabled: true, event: 'wt.hit_taken', effect: { type: 'flash', color: '#ff0000', duration_ms: 900 }, devices: null, scale_by_value: true },
  { enabled: true, event: 'wt.fire', effect: { type: 'pulse', color: '#ff4600', count: 2, period_ms: 700 }, devices: null, scale_by_value: false },
  { enabled: true, event: 'wt.crew_lost', effect: { type: 'flash', color: '#ff2800', duration_ms: 1000 }, devices: null, scale_by_value: false },
  { enabled: true, event: 'wt.destroyed', effect: { type: 'pulse', color: '#ff0000', count: 3, period_ms: 800 }, devices: null, scale_by_value: false },
  { enabled: true, event: 'wt.mission_success', effect: { type: 'sweep', color: '#00ff50', duration_ms: 2000, angle: 0, width: 0.25 }, devices: null, scale_by_value: false },
  { enabled: true, event: 'wt.mission_fail', effect: { type: 'sweep', color: '#ff0000', duration_ms: 2000, angle: 180, width: 0.25 }, devices: null, scale_by_value: false },
  { enabled: true, event: 'wt.overspeed', effect: { type: 'flash', color: '#ff0000', duration_ms: 600 }, devices: null, scale_by_value: false, hold: 'wt.overspeed' },
  { enabled: true, event: 'wt.overg', effect: { type: 'solid', color: '#ffb000', duration_ms: 1000, fade_ms: 150 }, devices: null, scale_by_value: false, hold: 'wt.overg' },
];

/** Minecraft's events as its template lists them, and the service's defaults (crates/candela-core/src/scene/minecraft.rs, reactions()). */
const MC_TEMPLATE = JSON.parse(readFileSync(new URL('../../crates/candela-games/src/templates/minecraft.json', import.meta.url), 'utf8'));
const MC_EVENTS = MC_TEMPLATE.events.map((e) => ({ name: `minecraft.${e.name}`, description: e.description, ...(['low_health', 'underwater'].includes(e.name) ? { state: `minecraft.${e.name}` } : {}) }));
const SERVICE_MC = [
  { enabled: true, event: 'minecraft.damage', effect: { type: 'flash', color: '#ff0000', duration_ms: 900 }, devices: null, scale_by_value: true },
  { enabled: true, event: 'minecraft.low_health', effect: { type: 'pulse', color: '#ff0000', count: 2, period_ms: 1200 }, devices: null, scale_by_value: false, hold: 'minecraft.low_health' },
  { enabled: true, event: 'minecraft.death', effect: { type: 'pulse', color: '#ff0000', count: 3, period_ms: 800 }, devices: null, scale_by_value: false },
  { enabled: true, event: 'minecraft.level_up', effect: { type: 'ripple', color: '#8cff28', duration_ms: 1600, width: 0.15, origin: null }, devices: null, scale_by_value: false },
  { enabled: true, event: 'minecraft.totem', effect: { type: 'ripple', color: '#ffbe00', duration_ms: 1600, width: 0.15, origin: null }, devices: null, scale_by_value: false },
];

const MINE = { enabled: true, event: 'gpu.hot', effect: { type: 'flash', color: '#ff00ff', duration_ms: 500 }, devices: null, scale_by_value: false };
const OTHER_GAME = { enabled: true, event: 'cs2.kill', effect: { type: 'ripple', color: '#00ff00', duration_ms: 900, width: 0.12, origin: null }, devices: null, scale_by_value: false };

test('War Thunder’s Recommended pack is exactly the service’s defaults, in their order', () => {
  assert.deepEqual(applyPack([], 'wt', WT_EVENTS, 'recommended'), SERVICE_WT);
  assert.equal(packOf(SERVICE_WT, 'wt', WT_EVENTS), 'recommended');
  // As the service sends numbers back (angle 0.0, 32-bit widths), it still fits.
  const echoed = SERVICE_WT.map((r) => ({ ...r, effect: { ...r.effect, ...(r.effect.width ? { width: Math.fround(r.effect.width) } : {}) } }));
  assert.equal(packOf(echoed, 'wt', WT_EVENTS), 'recommended');
});

test('Minecraft’s Recommended pack is exactly the service’s defaults, and its table knows every event of the template', () => {
  assert.deepEqual(applyPack([], 'minecraft', MC_EVENTS, 'recommended'), SERVICE_MC);
  assert.equal(packOf(SERVICE_MC, 'minecraft', MC_EVENTS), 'recommended');
  assert.deepEqual(Object.keys(GAME_PACKS.minecraft).sort(), MC_TEMPLATE.events.map((e) => e.name).sort());
  // The held pulse is for the event that has a state.
  const low = MC_EVENTS.find((e) => e.name === 'minecraft.low_health');
  assert.deepEqual(looksFor('minecraft', low).map((l) => l.id), ['slow_red_pulses_hold', 'one_red_pulse', 'red_steady', 'amber_steady', 'white_flash']);
});

test('a game’s tints: the layers whose opacity follows it, switched together, others left alone; Undo by name', () => {
  const tint = (name, signal, enabled = true) => ({ name, enabled, effect: { type: 'solid', color: '#b41e00' }, opacity: { signal, output: [0, 0.6] } });
  const layers = [{ name: 'Rainbow', enabled: true, opacity: 1 }, tint('Minecraft: Nether', 'minecraft.nether'), tint('Minecraft: The End', 'minecraft.end', false), tint('Heat', 'gpu.temp')];
  assert.deepEqual(gameLayers(layers, 'minecraft').map((l) => l.name), ['Minecraft: Nether', 'Minecraft: The End']);
  assert.deepEqual([tintsOn(layers, 'minecraft'), tintsOn(layers, 'wt'), tintsOn(undefined, 'wt')], [1, 0, 0]);
  const off = setTints(layers, 'minecraft', false);
  assert.equal(tintsOn(off, 'minecraft'), 0);
  assert.ok(off[0] === layers[0] && off[2] === layers[2] && off[3] === layers[3], 'only what changes is new');
  assert.equal(tintsOn(setTints(off, 'minecraft', true), 'minecraft'), 2);
  assert.deepEqual(undoTints(off, layers, 'minecraft'), layers, 'the one that was off stays off');
  assert.deepEqual(undoTints([tint('New', 'minecraft.rain')], layers, 'minecraft'), [tint('New', 'minecraft.rain')]);
});

test('a pack leaves other games’ and the user’s own reactions alone, in their places', () => {
  const before = [MINE, ...SERVICE_WT, OTHER_GAME];
  const after = applyPack(before, 'wt', WT_EVENTS, 'intense');
  assert.equal(after[0], MINE);
  assert.equal(after.at(-4), OTHER_GAME, 'cs2 stays where it was; new ones come at the end');
  assert.equal(packOf(after, 'wt', WT_EVENTS), 'intense');
  assert.equal(packOf(after, 'cs2', [{ name: 'cs2.kill' }]), '');
  const off = applyPack(after, 'wt', WT_EVENTS, 'off');
  assert.equal(countOn(off, 'wt'), 0);
  assert.equal(off.length, after.length, 'Off keeps them, switched off');
  assert.equal(packOf(off, 'wt', WT_EVENTS), 'off');
  assert.equal(off[0], MINE);
  assert.deepEqual(off.find((r) => r.event === 'cs2.kill'), OTHER_GAME);
});

test('Off also turns off the game’s patterns; other packs leave them', () => {
  const pattern = { ...MINE, event: 'wt.*' };
  assert.equal(applyPack([pattern], 'wt', WT_EVENTS, 'recommended')[0], pattern);
  assert.equal(applyPack([pattern], 'wt', WT_EVENTS, 'off')[0].enabled, false);
});

test('a reaction limited to some devices keeps them when its look changes', () => {
  const r = { ...SERVICE_WT[0], devices: ['virtual:hub'] };
  const [next] = setLook([r], 'wt.kill', LOOKS.big_gold_ring);
  assert.deepEqual(next.devices, ['virtual:hub']);
  assert.ok(isLook(next, LOOKS.big_gold_ring));
  assert.equal(packOf([next], 'wt', [{ name: 'wt.kill' }]), 'intense', 'devices aside, it is Intense’s look');
});

test('a hand-made change makes the user’s own mix; Undo puts the game back', () => {
  const changed = setLook(SERVICE_WT, 'wt.kill', LOOKS.white_flash);
  assert.equal(packOf(changed, 'wt', WT_EVENTS), '');
  const before = [MINE, ...changed];
  const after = applyPack(before, 'wt', WT_EVENTS, 'subtle');
  assert.deepEqual(undoGame(after, before, 'wt'), before);
  // Something else changed meanwhile: it stays, and the game's reactions come back.
  const meanwhile = [...after, OTHER_GAME];
  const back = undoGame(meanwhile, before, 'wt');
  assert.ok(back.includes(OTHER_GAME) && back.includes(MINE));
  assert.deepEqual(back.filter((r) => r.event.startsWith('wt.')), changed);
});

test('a row’s switch: off keeps the look, on brings it back; with none it adds the look', () => {
  const off = setOn(SERVICE_WT, 'wt.kill', false, LOOKS.gold_ring);
  assert.equal(shownReaction(off, 'wt.kill')?.enabled, false);
  assert.equal(off.length, SERVICE_WT.length);
  const on = setOn(off, 'wt.kill', true, LOOKS.white_flash);
  assert.deepEqual(shownReaction(on, 'wt.kill'), SERVICE_WT[0], 'its own look, not the one offered');
  const added = setOn([], 'wt.low_fuel', true, LOOKS.amber_pulses);
  assert.deepEqual(added, [reactionOf(LOOKS.amber_pulses, 'wt.low_fuel')]);
});

test('two reactions to one event: a look keeps one on and turns the other off', () => {
  const two = [SERVICE_WT[0], { ...SERVICE_WT[0], effect: { ...SERVICE_WT[0].effect, color: '#00ffff' } }];
  const next = setLook(two, 'wt.kill', LOOKS.gold_ring);
  assert.equal(next.filter((r) => r.enabled !== false).length, 1);
  assert.equal(next[0], two[0], 'the one that already plays it is kept as it is');
  assert.equal(next[1].enabled, false);
});

test('the held overspeed look holds on the event’s own signal', () => {
  const r = reactionOf(LOOKS.red_hold, 'wt.overspeed');
  assert.equal(r.hold, 'wt.overspeed');
  const overspeed = SERVICE_WT.find((x) => x.event === 'wt.overspeed');
  assert.ok(isLook(overspeed, LOOKS.red_hold));
  assert.ok(!isLook({ ...overspeed, hold: undefined }, LOOKS.red_hold));
  assert.equal(lookOf({ ...overspeed, effect: { ...overspeed.effect, color: '#123456' } }), null);
});

test('an event with a state is offered the steady looks; over-G is steady amber, held', () => {
  const overg = WT_EVENTS.find((e) => e.name === 'wt.overg');
  assert.deepEqual(looksFor('wt', overg).map((l) => l.id), ['amber_steady', 'amber_pulses_hold', 'soft_amber_steady', 'red_steady', 'white_flash']);
  assert.deepEqual(['subtle', 'recommended', 'intense'].map((p) => lookFor('wt', overg, /** @type {any} */ (p))?.id), ['soft_amber_steady', 'amber_steady', 'amber_pulses_hold']);
  const low = WT_EVENTS.find((e) => e.name === 'wt.low_fuel');
  assert.ok(looksFor('wt', low).some((l) => l.id === 'red_steady'), 'any state: low fuel too');
  const end = WT_EVENTS.find((e) => e.name === 'wt.match_end');
  assert.equal(looksFor('wt', { ...end, state: 'wt.match_end' })[0].id, 'white_flash', 'an event no pack lights starts with the plain flash');
  const kill = WT_EVENTS.find((e) => e.name === 'wt.kill');
  assert.ok(looksFor('wt', kill).every((l) => !l.hold), 'a moment is never offered a look that lasts');
  // The steady looks hold on the event's own signal and read back as themselves.
  const r = reactionOf(LOOKS.amber_steady, 'wt.overg');
  assert.deepEqual(r, SERVICE_WT.at(-1));
  assert.equal(lookOf({ ...r, effect: { type: 'solid', color: '#ffb000' } })?.id, 'amber_steady', 'the service’s defaults left out');
  assert.equal(lookOf({ ...r, hold: undefined }), null, 'not held: not the look');
  assert.equal(LOOKS.red_steady.label, 'Red while it lasts, steady');
});

test('every look is valid and readable: known kinds, hex colours, strobes at most 3 Hz', () => {
  for (const l of Object.values(LOOKS)) {
    assert.match(l.effect.color, /^#[0-9a-f]{6}$/, l.id);
    assert.ok(['flash', 'ripple', 'pulse', 'strobe', 'sweep', 'solid'].includes(l.effect.type), l.id);
    if (l.effect.type === 'strobe') assert.ok(l.effect.hz <= MAX_HZ && MAX_HZ <= 3, l.id);
    // Not too dark to see on LEDs: the brightest channel at least 128.
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(l.effect.color.slice(i, i + 2), 16));
    assert.ok(Math.max(r, g, b) >= 128, `${l.id} is bright enough`);
    assert.ok(l.label && l.label[0] === l.label[0].toUpperCase(), l.id);
  }
  // Every table names only looks that exist.
  for (const [game, table] of Object.entries(GAME_PACKS)) {
    for (const [ev, row] of Object.entries(table)) for (const id of row) assert.ok(id === null || LOOKS[id], `${game}.${ev}: ${id}`);
  }
  assert.deepEqual(PACKS.map((p) => p.id), ['off', 'subtle', 'recommended', 'intense']);
});

test('packs grow: what Subtle lights, Recommended lights too, and Intense lights what Recommended does', () => {
  for (const [game, table] of Object.entries(GAME_PACKS)) {
    for (const [ev, [subtle, rec, intense]] of Object.entries(table)) {
      if (subtle) assert.ok(rec, `${game}.${ev}: Subtle without Recommended`);
      if (rec) assert.ok(intense, `${game}.${ev}: Recommended without Intense`);
    }
  }
});

test('any other game gets packs by what its events mean', () => {
  const cases = {
    kill: 'good', headshot: 'good', goal: 'good', level_up: 'level', mvp: 'win', round_won: 'win', victory: 'win',
    died: 'death', death: 'death', destroyed: 'death', defeat: 'loss', round_lost: 'loss', goal_against: 'loss', mission_fail: 'loss',
    hurt: 'hurt', hit_taken: 'hurt', damage: 'hurt', low_health: 'low_health', low_fuel: 'warn', heat_warning: 'warn',
    kickoff: 'start', lights_out: 'start', match_start: 'start', respawn: 'start', match_end: 'end', fire_out: 'end',
    hit: 'hit', fire: 'fire', jump: 'other', docked: 'other',
  };
  for (const [name, want] of Object.entries(cases)) assert.equal(meaning(name), want, name);
  assert.equal(meaning('hull_damage', 'Hull damage; the value is the hull lost (0 to 1)'), 'hurt_value');

  const events = [{ name: 'mine.kill' }, { name: 'mine.died' }, { name: 'mine.jump' }, { name: 'mine.hull_damage', description: 'the value is the hull lost' }];
  const rec = applyPack([], 'mine', events, 'recommended');
  assert.deepEqual(rec.map((r) => [r.event, lookOf(r)?.id]), [['mine.kill', 'gold_ring'], ['mine.died', 'three_red_pulses'], ['mine.hull_damage', 'red_flash_scaled']]);
  assert.equal(packOf(rec, 'mine', events), 'recommended');
  assert.equal(lookFor('mine', { name: 'mine.jump' }, 'intense')?.id, 'white_flash', 'a neutral flash for anything else');
  assert.ok(looksFor('mine', { name: 'mine.jump' }).some((l) => l.id === 'white_flash'));
});

test('the events: names in full, no event twice, a table’s in its order first', () => {
  const list = orderEvents('cs2', [{ name: 'round_won', description: 'Your team won the round' }, { name: 'round_won', description: 'None' }, { name: 'cs2.kill' }, { name: 'custom' }]);
  assert.deepEqual(list.map((e) => e.name), ['cs2.kill', 'cs2.round_won', 'cs2.custom']);
});

test('descriptions in plain words: the heading, and the rest as a note', () => {
  assert.deepEqual(eventText({ name: 'wt.hit_taken', description: 'You were hit; the value is 0.5, or 1 for severe damage (needs player_name)' }, 'wt'),
    { title: 'You were hit', note: 'The value is 0.5, or 1 for severe damage. Needs your in-game name.' });
  assert.deepEqual(eventText({ name: 'wt.overspeed', description: 'Your aircraft flies too fast for its airframe (near its airspeed or Mach limit)' }, 'wt'),
    { title: 'Your aircraft flies too fast for its airframe', note: 'Near its airspeed or Mach limit.' });
  assert.equal(eventText({ name: 'rocket_league.blue_won', description: 'None' }, 'rocket_league').title, 'Blue won');
});

/* ─── The reactions in groups (Lighting › Effects) ─── */

const SOURCES = [{ id: 'wt', name: 'War Thunder', events: WT_EVENTS }, { id: 'cs2', name: 'Counter-Strike 2', events: [{ name: 'kill' }] }];
const KEY = { enabled: true, event: 'key_press', effect: { type: 'flash', color: '#ffffff', duration_ms: 450 }, devices: null, scale_by_value: false };

test('the reactions in groups: a game’s by its id (patterns too), signal events’ as sensors, the rest as other', () => {
  const pattern = { ...MINE, event: 'wt.*' };
  const list = [...SERVICE_WT, MINE, OTHER_GAME, KEY, pattern, { ...KEY, event: 'obs.started' }];
  const groups = groupReactions(list, { sources: SOURCES, ruleEvents: ['gpu.hot'] });
  assert.deepEqual(groups.map((g) => g.key), ['game:cs2', 'game:wt', 'sensors', 'other'], 'games by name, then sensors and other');
  const wt = groups.find((g) => g.key === 'game:wt');
  assert.equal(wt?.items.length, SERVICE_WT.length + 1, 'its pattern is the game’s');
  assert.deepEqual(wt?.items.at(-1), { r: pattern, i: list.indexOf(pattern) }, 'each item keeps its place in the flat list');
  assert.deepEqual(groups.find((g) => g.key === 'sensors')?.items.map((x) => x.r), [MINE]);
  assert.deepEqual(groups.find((g) => g.key === 'other')?.items.map((x) => x.r.event), ['key_press', 'obs.started']);
  assert.equal(groupKeyOf('cs2.kill', SOURCES, []), 'game:cs2');
  assert.equal(groupKeyOf('wtx.kill', SOURCES, []), 'other', 'a prefix is the id and a dot');
  // A game with events and no reactions still has its row (to turn it on); empty sensors and other don't.
  assert.deepEqual(groupReactions([], { sources: SOURCES }).map((g) => g.key), ['game:cs2', 'game:wt']);
  assert.ok(FOLD_AT >= 2);
});

test('a game’s row: how many reactions, how many on, and its pack or the user’s own mix', () => {
  assert.deepEqual(gameSummary(SERVICE_WT, 'wt', WT_EVENTS), { total: SERVICE_WT.length, on: SERVICE_WT.length, pack: 'recommended' });
  const off = applyPack(SERVICE_WT, 'wt', WT_EVENTS, 'off');
  assert.deepEqual(gameSummary(off, 'wt', WT_EVENTS), { total: SERVICE_WT.length, on: 0, pack: 'off' });
  const mine = SERVICE_WT.map((r, i) => (i === 0 ? { ...r, effect: { ...r.effect, color: '#123456' } } : r));
  assert.equal(gameSummary(mine, 'wt', WT_EVENTS).pack, '');
  assert.equal(gameSummary(SERVICE_WT, 'wt', []).pack, '', 'without its events no pack fits, but it isn’t off');
});

test('a game’s rows: each event in order, a row per reaction or one without, then its patterns', () => {
  const list = [{ ...MINE, event: 'wt.*' }, ...SERVICE_WT.slice(0, 2), { ...SERVICE_WT[0], enabled: false }];
  const rows = gameRows(list, 'wt', WT_EVENTS);
  assert.deepEqual(rows.slice(0, 4).map((x) => [x.event, x.i]), [['wt.kill', 1], ['wt.kill', 3], ['wt.hit', 2], ['wt.hit_taken', -1]]);
  assert.equal(rows.filter((x) => !x.r).length, WT_EVENTS.length - 2, 'every event without a reaction has its row');
  assert.deepEqual(rows.at(-1), { event: 'wt.*', ev: null, r: list[0], i: 0 });
});

test('War Thunder’s warnings, kept in a profile, neither show nor count without a table of aircraft limits', () => {
  const without = WT_EVENTS.filter((e) => !['wt.overspeed', 'wt.overg'].includes(e.name));
  const n = SERVICE_WT.length - 2;
  assert.deepEqual(gameSummary(SERVICE_WT, 'wt', without), { total: n, on: n, pack: 'recommended' });
  assert.equal(countOn(SERVICE_WT, 'wt', without), n);
  assert.equal(countOn(SERVICE_WT, 'wt', []), SERVICE_WT.length, 'its events aren’t known yet');
  assert.ok(gameRows(SERVICE_WT, 'wt', without).every((x) => !x.event.startsWith('wt.over')));
  const [wt] = groupReactions(SERVICE_WT, { sources: [{ id: 'wt', name: 'War Thunder', events: without }] });
  assert.equal(wt.items.length, n);
  assert.equal(eventWords('wt.overg', { sources: [{ id: 'wt', name: 'War Thunder', events: without }] }).text, 'War Thunder: too many G for the wings');
});

test('a game’s switch: off turns all its reactions off; on puts back what was, else turns one per event on, else Recommended', () => {
  const list = [MINE, ...SERVICE_WT];
  const off = switchGame(list, 'wt', WT_EVENTS, false);
  assert.equal(countOn(off, 'wt'), 0);
  assert.equal(off[0], MINE, 'other reactions untouched');
  assert.deepEqual(switchGame(off, 'wt', WT_EVENTS, true, list), list, 'what it was, given');
  const back = switchGame(off, 'wt', WT_EVENTS, true);
  assert.equal(countOn(back, 'wt'), SERVICE_WT.length, 'one per event on again, as it was');
  // Two reactions to one event: only the first goes on.
  const two = switchGame([{ ...SERVICE_WT[0], enabled: false }, { ...SERVICE_WT[0], enabled: false }], 'wt', WT_EVENTS, true);
  assert.deepEqual(two.map((r) => r.enabled), [true, false]);
  assert.deepEqual(switchGame([MINE], 'wt', WT_EVENTS, true), [MINE, ...SERVICE_WT], 'none yet: the Recommended pack');
});

test('a game added from its template: the Recommended pack, unless the profile has reactions to it already or the pack lights nothing', () => {
  const events = [{ name: 'kill', description: 'You got a kill' }, { name: 'died', description: 'You died' }];
  const other = { enabled: true, event: 'wt.kill', effect: { type: 'flash', color: '#ffffff' } };
  const lit = firstReactions([other], 'cs2', events);
  assert.deepEqual(lit?.map((r) => r.event), ['wt.kill', 'cs2.kill', 'cs2.died']);
  assert.deepEqual(lit?.slice(1), applyPack([], 'cs2', events, 'recommended'));
  assert.equal(firstReactions([other, { enabled: false, event: 'cs2.kill', effect: { type: 'flash', color: '#ff0000' } }], 'cs2', events), null, 'one of its own, even off');
  assert.equal(firstReactions([], 'dcs', [{ name: 'gear_down', description: 'Gear down' }]), null, 'a pack that lights nothing');
});
