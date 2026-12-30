// The rules of programs that start with a game (js/lib/companions.js): a game added
// to the rule that has the program already, one taken away, paths, names, states.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cleanPath, gameNames, isProgramPath, rulesOf, startsWith, stateOf, titleOf, withGame, withoutGame, withPicked } from '../js/lib/companions.js';
import { gameOf, libraryGames } from '../js/lib/game-library.js';

const TRACKIR = 'C:\\Program Files (x86)\\TrackIR5\\TrackIR5.exe';
/** @param {Partial<import('../js/lib/companions.js').Companion>} [more] */
const rule = (more = {}) => ({ enabled: true, name: 'TrackIR 5', games: ['aces.exe'], when: [], program: TRACKIR, args: '', close: true, ...more });

const WT = { process: 'aces.exe', ids: ['aces.exe', 'launcher.exe'], programs: ['aces.exe', 'launcher.exe'] };
const SC = { process: 'StarCitizen.exe', programs: ['StarCitizen.exe'] };
const SE2 = { process: 'SpaceEngineers2.exe', programs: ['SpaceEngineers2.exe', 'svgo-win.exe', 'node.exe'] };
const OTHER = { process: 'Other.exe', programs: ['Other.exe', 'node.exe', 'launcher.exe'] };
const ALL = [SC, OTHER, WT, SE2];

test('a game joins the rule that starts the program already, else a rule is made; only the game is named', () => {
  assert.deepEqual(withGame([], { program: TRACKIR, name: 'TrackIR 5' }, WT, ALL), [rule({ close: false })]);
  const both = withGame([rule({ enabled: false })], { program: TRACKIR.toUpperCase() }, SC, ALL);
  assert.deepEqual(both, [rule({ games: ['aces.exe', 'StarCitizen.exe'] })], 'switched on, its choices kept');
  assert.deepEqual(withGame(both, { program: TRACKIR }, SC, ALL), both, 'once');
  // Two rules with other arguments: the game's own one stays its own.
  const two = [rule({ args: '-a', games: ['x.exe'] }), rule({ args: '-b' })];
  assert.deepEqual(withGame(two, { program: TRACKIR }, WT, ALL), two);
});

test('a game is taken out of its rule; a rule without games goes', () => {
  const r = rule({ games: ['ACES', 'StarCitizen.exe'] });
  assert.deepEqual(withoutGame([r], r, WT, ALL), [rule({ games: ['StarCitizen.exe'] })]);
  assert.deepEqual(withoutGame([rule(), rule({ args: '-b' })], rule(), WT, ALL), [rule({ args: '-b' })]);
});

test('a rule with the file names of older versions: shown with its games, and names the game once it is added again', () => {
  const old = rule({ games: [], when: ['SpaceEngineers2.exe', 'svgo-win.exe', 'node.exe', 'my.exe'] });
  assert.ok(startsWith(old, SE2, ALL));
  assert.deepEqual(withGame([old], { program: TRACKIR }, SE2, ALL), [rule({ games: ['SpaceEngineers2.exe'], when: ['my.exe'] })]);
  assert.deepEqual(withoutGame([old], old, SE2, ALL), [rule({ games: [], when: ['my.exe'] })]);
  // A program chosen on its own stays when a game that ships it is added.
  const own = rule({ games: [], when: ['node.exe'] });
  assert.deepEqual(withGame([own], { program: TRACKIR }, SE2, ALL), [rule({ games: ['SpaceEngineers2.exe'], when: ['node.exe'] })]);
});

test('a rule’s game is one game: the one with that program first, else the only one that has it', () => {
  assert.equal(gameOf('spaceengineers2', ALL), SE2);
  assert.equal(gameOf('launcher.exe', ALL), WT, 'the store’s entry of the same game');
  assert.equal(gameOf('svgo-win.exe', ALL), SE2);
  assert.equal(gameOf('node.exe', ALL), null, 'two games have it');
  assert.ok(!startsWith(rule({ games: ['SpaceEngineers2.exe'] }), OTHER, ALL));
});

test('chosen programs: a store’s game is named as a game, what was there stays as it was', () => {
  const known = [{ process: 'Elden.exe', sources: ['steam'] }, { process: 'cs2.exe', sources: ['candela'] }, { process: 'Old.exe', sources: ['epic'] }];
  assert.deepEqual(withPicked({ games: ['aces.exe', 'gone.exe'], when: ['old.exe', 'x.exe'] }, ['aces.exe', 'old.exe', 'elden.exe', 'cs2.exe', 'my.exe'], known),
    { games: ['aces.exe', 'elden.exe'], when: ['old.exe', 'cs2.exe', 'my.exe'] });
});

test('paths as pasted, and only those the service takes', () => {
  assert.equal(cleanPath(` "${TRACKIR}" `), TRACKIR);
  for (const p of [TRACKIR, 'd:\\a.LNK', 'C:/x/a.exe']) assert.ok(isProgramPath(p), p);
  for (const p of ['', 'a.exe', '\\\\server\\s\\a.exe', 'C:\\a.bat', 'C:\\a:b.exe', 'C:\\x\\.', 'C:a.exe']) assert.ok(!isProgramPath(p), p);
  assert.equal(titleOf({ program: 'C:\\Menu\\OBS Studio.lnk' }), 'OBS Studio');
});

test('names, states and the settings', () => {
  const games = [{ process: 'aces.exe', name: 'War Thunder', others: ['launcher.exe'] }];
  assert.deepEqual(gameNames({ games: [], when: ['launcher.exe', 'ACES', 'my.exe'] }, games), ['War Thunder', 'my.exe']);
  assert.deepEqual(gameNames({ games: ['aces', 'gone.exe'], when: ['launcher.exe'] }, games), ['War Thunder', 'gone.exe', 'launcher.exe'], 'a launcher alone is any launcher');
  const states = [{ program: TRACKIR, args: '', state: 'started', at: 5 }];
  assert.equal(stateOf(states, rule())?.state, 'started');
  assert.equal(stateOf(states, rule({ args: '-b' })), null);
  assert.deepEqual(rulesOf({ games: { companions: [{ when: ['a'], program: 'C:\\a.exe' }, 5] } }), [{ enabled: true, name: '', games: [], when: ['a'], program: 'C:\\a.exe', args: '', close: false }]);
  assert.deepEqual(rulesOf({ games: {} }), []);
  // A game with a program of its own counts as set.
  const programs = { games: [{ process: 'aces.exe', name: 'War Thunder', sources: ['steam'] }] };
  assert.equal(libraryGames({ programs })[0].set, false);
  assert.equal(libraryGames({ programs, companions: [rule()] })[0].set, true);
  assert.equal(libraryGames({ programs, companions: [rule({ games: [], when: ['aces'] })] })[0].set, true);
  // So does a store's program that is no game: it is in the library then.
  const app = { games: [{ process: 'wallpaper64.exe', name: 'Wallpaper Engine', sources: ['steam'], kind: /** @type {const} */ ('app') }] };
  assert.equal(libraryGames({ programs: app }).length, 0);
  assert.equal(libraryGames({ programs: app, companions: [rule({ when: ['wallpaper64.exe'] })] })[0].set, true);
});
