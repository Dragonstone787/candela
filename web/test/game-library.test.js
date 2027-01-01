import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  autoProfileOf, canAdd, filterCounts, filterLibrary, initials, isGameHere, isHere, libraryGames, librarySections, matches, notHere, osdRulesOf, programKey,
  setAutoProfile, sheetHref, sheetOf, soundRowOf, tileColors, tileState,
} from '../js/lib/game-library.js';

const games = [
  { id: 'wt', name: 'War Thunder', source: 'module', installed: true, process: 'aces.exe' },
  { id: 'cs2', name: 'Counter-Strike 2', source: 'template', installed: false, process: 'cs2.exe' },
  { id: 'my', name: 'assetto corsa', source: 'adapter', installed: true, enabled: true },
  { id: 'ets2', name: 'Euro Truck Simulator 2', source: 'template', installed: false },
];

test('a tile says what it can do', () => {
  assert.equal(tileState(games[0], false), 'add');
  assert.equal(tileState(games[0], true), 'running');
  assert.equal(tileState({ id: 'wt', source: 'builtin', enabled: true, needs_setup: true }, false), 'setup');
  assert.equal(tileState({ id: 'x', source: 'adapter', enabled: false }, false), 'off');
  assert.equal(tileState({ id: 'x', source: 'adapter', enabled: false, error: 'not valid JSON' }, false), 'error', 'a file that can’t be used is no mere off');
  assert.equal(tileState(games[2], false), null);
  assert.ok(canAdd(games[1]) && !canAdd(games[2]));
});

test('drawn tiles have steady colours and initials', () => {
  assert.deepEqual(tileColors('War Thunder'), tileColors('War Thunder'));
  assert.notEqual(tileColors('War Thunder').hue, tileColors('Counter-Strike 2').hue);
  assert.match(tileColors('x').top, /^hsl\(\d+ 26% 34%\)$/);
  assert.equal(initials('War Thunder'), 'WT');
  assert.equal(initials('Counter-Strike 2'), 'CS');
  assert.equal(initials('—'), '?');
});

/* ─── The library: the games on this PC ─── */

const P = (process, name, sources, extra = {}) => ({ process, name, sources, steam_app: null, icon: null, running: false, others: [], ...extra });
const PROGRAMS = {
  front: { process: 'EldenRing.exe', fullscreen: true },
  running: ['eldenring.exe', 'discord.exe', 'hades2'],
  games: [
    P('eldenring.exe', 'ELDEN RING', ['steam'], { steam_app: 1245620, running: true, front: true }),
    P('cs2.exe', 'Counter-Strike 2', ['candela', 'profiles', 'steam'], { steam_app: 730, icon: '/api/games/icons/cs2' }),
    P('Cyberpunk2077.exe', 'Cyberpunk 2077', ['steam'], { steam_app: 1091500 }),
    P('bg3.exe', "Baldur's Gate 3", ['steam'], { others: ['bg3_dx11.exe'] }),
    P('hades2.exe', 'Hades II', ['steam'], { running: true }),
    P('Fortnite.exe', 'Fortnite', ['epic']),
    P('obs64.exe', 'obs64.exe', ['profiles']),
    P('ets2.exe', 'Euro Truck Simulator 2', ['candela']),
    P('aces.exe', 'War Thunder', ['candela']),
    P('launcher.exe', 'War Thunder', ['steam'], { steam_app: 236390, others: ['aces.exe'], icon: '/api/programs/icons/steam/236390' }),
    P('Zeta.exe', 'Zeta', ['steam']),
  ],
};
const CATALOG = [
  { id: 'cs2', name: 'Counter-Strike 2', source: 'template', process: 'cs2.exe', installed: true },
  { id: 'ets2', name: 'Euro Truck Simulator 2', source: 'template', process: 'ets2.exe', installed: false },
  { id: 'wt', name: 'War Thunder', source: 'builtin', process: 'aces.exe', installed: true, enabled: true },
  { id: 'my', name: 'Barotrauma', source: 'adapter', installed: false, enabled: true },
];
const RULES = [
  { enabled: true, process: 'cs2.exe', profile: 'Night', pause_devices: [] },
  { enabled: true, process: 'obs64.exe', profile: 'Stream', pause_devices: [] },
  { enabled: true, process: '', profile: 'Late', pause_devices: [], time: { from: '22:00', to: '07:00' } },
  { enabled: true, process: 'BG3_dx11', profile: 'Night', pause_devices: ['ram'], time: { from: '18:00', to: '20:00' } },
];
const OSD = {
  allow: ['zeta.exe'], block: ['Cyberpunk2077'],
  groups: [
    { id: 'g1', name: 'Stats', when: 'only', programs: ['cs2.exe', 'aces'] },
    { id: 'g2', name: 'Sub', parent: 'g1', when: 'group', programs: [] },
    { id: 'g3', name: 'Everywhere', when: 'always', programs: ['cs2.exe'] },
  ],
  layers: [{ id: 'l1', name: 'Clock', when: 'except', programs: ['CS2'], enabled: false }],
};
const SOUND = { enabled: true, rows: [{ program: 'Cyberpunk2077.exe', headphones: 'bass_boost', chatmix: -40 }] };
const data = {
  programs: PROGRAMS, catalog: CATALOG, rules: RULES, osd: OSD, sound: SOUND,
  reactions: [{ enabled: true, event: 'wt.kill' }, { enabled: false, event: 'wt.hit' }, { enabled: true, event: 'cs2.kill' }],
  live: [{ id: 'wt', status: { running: false } }],
};

test('programs are compared without case and .exe', () => {
  assert.equal(programKey(' Cyberpunk2077.EXE '), 'cyberpunk2077');
  assert.equal(programKey(null), '');
});

test('the library: the games on this PC, the one in front first, then running, then those with something set, then by name', () => {
  const games = libraryGames(data);
  assert.deepEqual(games.map((g) => g.key), ['eldenring', 'hades2', 'bg3', 'game:my', 'cs2', 'cyberpunk2077', 'aces', 'zeta', 'fortnite']);
  const [elden, hades] = games;
  assert.ok(elden.front && elden.running, 'in front (its name in another case)');
  assert.ok(!hades.front && hades.running, 'running, as the service says');
});

test('a game runs only when the service says so, not when a program has the name of one beside it', () => {
  const programs = {
    front: { process: 'node.exe' }, running: ['node', 'spaceengineers2'],
    games: [P('SpaceEngineers2.exe', 'Space Engineers 2', ['steam'], { others: ['svgo-win.exe', 'node.exe'] })],
  };
  const [se2] = libraryGames({ programs });
  assert.ok(!se2.running && !se2.front);
});

test('a store’s program that is no game is in the library only with something set, and never runs there', () => {
  const we = P('wallpaper64.exe', 'Wallpaper Engine', ['steam'], { steam_app: 431960, kind: 'app', running: true, front: true, others: ['wallpaper32.exe'] });
  const programs = { front: null, running: ['wallpaper64'], games: [we, P('hades2.exe', 'Hades II', ['steam'], { kind: 'game' })] };
  assert.deepEqual(libraryGames({ programs }).map((g) => g.key), ['hades2']);
  for (const extra of [
    { rules: [{ enabled: true, process: 'wallpaper32.exe', profile: 'Night' }] },
    { osd: { block: ['wallpaper64.exe'] } },
    { sound: { rows: [{ program: 'wallpaper64' }] } },
  ]) {
    const games = libraryGames({ programs, ...extra });
    const g = games.find((x) => x.key === 'wallpaper64');
    assert.ok(g && g.app && g.set && !g.running && !g.front, JSON.stringify(extra));
    assert.deepEqual(librarySections(games).map((x) => [x.id, x.games.length]), [['others', 1], ['programs', 1]]);
  }
  // With a data source of the user's own it is a game Candela follows.
  const own = libraryGames({ programs, catalog: [{ id: 'we', source: 'adapter', process: 'wallpaper64.exe', enabled: true }] });
  assert.ok(own.some((g) => g.key === 'wallpaper64' && !g.app));
});

test('the sections: the games Candela can follow, then the others, each in the library’s order; none empty', () => {
  const games = libraryGames(data);
  assert.deepEqual(librarySections(games).map((s) => [s.id, s.games.map((g) => g.key)]), [
    ['events', ['game:my', 'cs2', 'aces']],
    ['others', ['eldenring', 'hades2', 'bg3', 'cyberpunk2077', 'zeta', 'fortnite']],
  ]);
  assert.deepEqual(librarySections(filterLibrary(games, 'lighting')).map((s) => s.id), ['events']);
  assert.deepEqual(librarySections([]), []);
});

test('a program only an automatic profile names, and a game Candela can follow not found here, are not in the library', () => {
  const keys = libraryGames(data).map((g) => g.key);
  assert.ok(!keys.includes('obs64'));
  assert.ok(!keys.includes('ets2'));
  assert.ok(!isGameHere(P('obs64.exe', '', ['profiles']), null));
  assert.ok(isGameHere(P('aces.exe', '', ['candela']), { id: 'wt', installed: true }));
  assert.ok(isGameHere(P('x.exe', '', ['epic']), null));
});

test('a game Candela follows that no store lists is here once it is added or runs', () => {
  const sc = (extra = {}) => ({ id: 'starcitizen', name: 'Star Citizen', process: 'StarCitizen.exe', installed: false, ...extra });
  const keysWith = (game, p = {}) => libraryGames({ programs: { games: [P('StarCitizen.exe', '', ['candela'], p)] }, catalog: [game] }).map((g) => g.key);
  assert.deepEqual(keysWith(sc({ source: 'module' })), [], 'not added, not running: not here');
  assert.deepEqual(keysWith(sc({ source: 'builtin', enabled: true })), ['starcitizen'], 'added');
  assert.deepEqual(keysWith(sc({ source: 'module' }), { running: true }), ['starcitizen'], 'its program runs');
  assert.ok(isHere(sc({ source: 'adapter' })) && isHere(sc({ source: 'module' }), true) && !isHere(sc({ source: 'module' })) && !isHere(null, true));
  assert.ok(!isGameHere(P('obs64.exe', '', ['profiles'], { running: true }), null), 'a program no game is');
});

test('a store’s entry for a game Candela follows under another program is one game, named by Candela’s program', () => {
  const wt = libraryGames(data).find((g) => g.game?.id === 'wt');
  assert.ok(wt);
  assert.equal(wt.process, 'aces.exe');
  assert.equal(wt.store, 'steam');
  assert.equal(wt.steamApp, 236390);
  assert.equal(wt.icon, '/api/programs/icons/steam/236390');
  assert.deepEqual(wt.programs, ['aces.exe', 'launcher.exe']);
  assert.equal(libraryGames(data).filter((g) => g.name === 'War Thunder').length, 1);
});

test('what is set for a game: lighting, automatic profile, on-screen display, sound', () => {
  const by = Object.fromEntries(libraryGames(data).map((g) => [g.key, g]));
  // Counter-Strike 2: a template, not added; a rule; a group only over it and a layer never over it (off).
  assert.deepEqual(by.cs2.lighting && { ...by.cs2.lighting, game: by.cs2.lighting.game.id }, { game: 'cs2', added: false, canAdd: true, state: 'add', reactions: 0 });
  assert.deepEqual(by.cs2.profile, { rules: [{ rule: RULES[0], i: 0 }], simple: true, profile: 'Night' });
  assert.deepEqual(by.cs2.osd.map((o) => [o.kind, o.name, o.when, o.enabled]), [['group', 'Stats', 'only', true], ['layer', 'Clock', 'except', false]]);
  assert.equal(by.cs2.sound, null);
  assert.ok(by.cs2.set);
  // War Thunder: added, one reaction on in the running profile.
  assert.equal(by.aces.lighting?.added, true);
  assert.equal(by.aces.lighting?.reactions, 1);
  assert.equal(by.aces.lighting?.state, null);
  // Cyberpunk: never under the display, and a sound row; no lighting.
  assert.equal(by.cyberpunk2077.lighting, null);
  assert.deepEqual(by.cyberpunk2077.osd.map((o) => [o.kind, o.when]), [['display', 'except']]);
  assert.equal(by.cyberpunk2077.sound, SOUND.rows[0]);
  // Baldur's Gate 3: a rule with a time names its other program: not one choice.
  assert.deepEqual(by.bg3.profile.simple, false);
  assert.equal(by.bg3.profile.profile, 'Night');
  // Nothing at all.
  assert.ok(!by.fortnite.set);
  assert.deepEqual(by.fortnite.profile, { rules: [], simple: true, profile: null });
  assert.equal(by.fortnite.store, 'epic');
});

test('a running integration makes a game Candela follows say Running', () => {
  const games = libraryGames({ ...data, live: [{ id: 'wt', status: { running: true } }] });
  assert.equal(games.find((g) => g.key === 'aces')?.lighting?.state, 'running');
});

test('the games Candela can follow that are not on this PC, by name', () => {
  assert.deepEqual(notHere(CATALOG, libraryGames(data)).map((g) => g.id), ['ets2']);
  assert.deepEqual(notHere(null, []), []);
});

test('an added game without a program (Minecraft) is in the library, runs as its data source says, and opens its page', () => {
  const minecraft = { id: 'minecraft', name: 'Minecraft', process: null, installed: false };
  const at = (source, live = [], extra = {}) => {
    const catalog = [...CATALOG, { ...minecraft, source, ...extra }];
    const games = libraryGames({ ...data, catalog, live, reactions: [{ enabled: true, event: 'minecraft.damage' }] });
    return { games, mc: games.find((g) => g.game?.id === 'minecraft'), more: notHere(catalog, games).map((g) => g.id) };
  };
  // Not added: with the others Candela didn't find.
  assert.equal(at('template').mc, undefined);
  assert.deepEqual(at('template').more, ['ets2', 'minecraft']);
  const added = at('adapter');
  assert.deepEqual(added.more, ['ets2']);
  assert.ok(added.mc && added.mc.set && !added.mc.running && !added.mc.front && !added.mc.app);
  assert.deepEqual({ ...added.mc.lighting, game: 0 }, { game: 0, added: true, canAdd: false, state: null, reactions: 1 });
  assert.equal(sheetHref(added.mc), '#/games/minecraft', 'its page: a sheet is about a program');
  assert.deepEqual([added.mc.profile.rules, added.mc.osd, added.mc.sound], [[], [], null], 'a rule without a program is not its');
  assert.equal(at('adapter', [], { enabled: false }).mc?.lighting?.state, 'off');
  // The mod sends: it runs, right behind the game in front.
  const running = at('adapter', [{ id: 'minecraft', status: { running: true } }]);
  assert.equal(running.mc?.lighting?.state, 'running');
  assert.deepEqual(running.games.slice(0, 3).map((g) => g.key), ['eldenring', 'hades2', 'game:minecraft']);
  // One that names a program not found here is still not here.
  assert.deepEqual(at('adapter', [], { process: 'mc.exe' }).more, ['ets2', 'minecraft']);
});

test('filters and the search', () => {
  const games = libraryGames(data);
  assert.deepEqual(filterCounts(games), { all: 9, lighting: 3, set: 6 });
  assert.deepEqual(filterLibrary(games, 'lighting').map((g) => g.key), ['game:my', 'cs2', 'aces']);
  assert.deepEqual(filterLibrary(games, 'set').map((g) => g.key), ['bg3', 'game:my', 'cs2', 'cyberpunk2077', 'aces', 'zeta']);
  assert.deepEqual(filterLibrary(games, 'all', 'EPIC').map((g) => g.key), ['fortnite']);
  assert.deepEqual(filterLibrary(games, 'all', 'launcher thunder').map((g) => g.key), ['aces'], 'every word, in any field');
  assert.deepEqual(filterLibrary(games, 'lighting', 'elden'), []);
  assert.ok(matches('', ['x']) && !matches('y', ['x', null]));
});

test('the automatic profile of a game: set, changed, removed, other rules left alone', () => {
  const added = setAutoProfile(RULES, 'Fortnite.exe', 'Night');
  assert.deepEqual(added.slice(0, 4), RULES);
  assert.deepEqual(added[4], { enabled: true, process: 'Fortnite.exe', profile: 'Night', pause_devices: [], game: true });
  const changed = setAutoProfile([{ ...RULES[0], enabled: false, game: false }, RULES[1]], 'CS2', 'Day');
  assert.deepEqual(changed, [{ ...RULES[0], profile: 'Day', enabled: true, game: true }, RULES[1]], 'picked from the games: a game');
  assert.deepEqual(setAutoProfile(RULES, 'cs2.exe', ''), RULES.slice(1), 'None removes its rule');
  const pausing = [{ enabled: true, process: 'cs2.exe', profile: 'Night', pause_devices: ['ram'] }];
  assert.deepEqual(setAutoProfile(pausing, 'cs2.exe', ''), [{ ...pausing[0], profile: '' }], 'a rule that pauses devices stays and only pauses them');
  assert.deepEqual(setAutoProfile(RULES, 'nothing.exe', ''), RULES);
  assert.deepEqual(setAutoProfile([{ enabled: true, process: 'launcher.exe', profile: 'A' }], 'aces.exe', 'B', ['launcher.exe']), [{ enabled: true, process: 'launcher.exe', profile: 'B', game: true }], 'a rule for another program of the game');
  assert.notEqual(setAutoProfile(RULES, 'cs2.exe', 'Night'), RULES, 'a new list');
});

test('the automatic profile: the first rule on chooses; none on is no profile', () => {
  const rules = [{ enabled: false, process: 'a.exe', profile: 'X' }, { enabled: true, process: 'A', profile: 'Y' }];
  assert.deepEqual(autoProfileOf(rules, ['a']).profile, 'Y');
  assert.equal(autoProfileOf(rules, ['a']).simple, false, 'two rules');
  assert.equal(autoProfileOf([rules[0]], ['a']).profile, null);
});

test('the on-screen display and sound of a game, from their settings', () => {
  assert.deepEqual(osdRulesOf(null, ['cs2']), []);
  assert.deepEqual(osdRulesOf({ groups: [{ id: 'g', when: 'only', programs: ['x'] }] }, ['cs2']), []);
  assert.deepEqual(osdRulesOf({ groups: [{ id: 'g', when: 'only', programs: ['CS2.exe'], hidden: true }] }, ['cs2']), [{ kind: 'group', id: 'g', name: 'g', when: 'only', enabled: false }]);
  assert.equal(soundRowOf(null, ['cs2']), null);
  assert.equal(soundRowOf({ rows: [{ program: 'CS2' }] }, ['cs2'])?.program, 'CS2');
});

test('the address of a game’s side sheet, and back', () => {
  const href = sheetHref({ process: 'Flight Simulator 2024.exe' });
  assert.equal(href, '#/games/this-pc/Flight%20Simulator%202024.exe');
  assert.equal(sheetOf(['this-pc', 'Flight Simulator 2024.exe']), 'flight simulator 2024');
  assert.equal(sheetOf(['this-pc']), '');
  assert.equal(sheetOf(['wt']), '', 'a game’s own page');
  assert.equal(sheetOf([]), '');
});

test('every event of every built-in game has its looks in a table: none is left to the guess', async () => {
  const { GAME_PACKS } = await import('../js/lib/game-library.js');
  const { readFileSync } = await import('node:fs');
  // The service's templates, as the demo recorded them (GET /api/adapters/templates).
  const { templates } = JSON.parse(readFileSync(new URL('../demo/data/adapters-templates.json', import.meta.url), 'utf8'));
  assert.ok(templates.length >= 10);
  const missing = templates.flatMap((/** @type {any} */ t) => (t.events || []).filter((/** @type {any} */ e) => !GAME_PACKS[t.id]?.[e.name]).map((/** @type {any} */ e) => `${t.id}.${e.name}`));
  assert.deepEqual(missing, []);
});

test('good news isn’t an alarm: shields back on, and an adapter’s own meaning before the guess', async () => {
  const { lookFor } = await import('../js/lib/game-library.js');
  assert.equal(lookFor('elite_journal', { name: 'elite_journal.shields_up' }, 'recommended'), null, 'shields back: no amber');
  assert.equal(lookFor('elite_journal', { name: 'elite_journal.shields_down' }, 'recommended')?.id, 'amber_pulses');
  assert.equal(lookFor('dcs', { name: 'dcs.high_g' }, 'recommended')?.id, 'amber_pulses', 'over-G as in War Thunder');
  // A game the user added: its own word, else the guess.
  assert.equal(lookFor('mine', { name: 'mine.shields_back', meaning: 'good' }, 'recommended')?.id, 'gold_ring');
  assert.equal(lookFor('mine', { name: 'mine.shields_back' }, 'recommended')?.id, 'amber_pulses');
});
