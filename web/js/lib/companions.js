// @ts-check
// Programs that start with a game (`games.companions` of `GET /api/settings`,
// docs/develop/api/settings.md): the rules as the Games page shows and changes them. Pure (no DOM).

import { isObj } from './util.js';
import { gameOf, programKey } from './game-library.js';

/**
 * A rule: when one of `games` (each by its `process` in `GET /api/programs`) or of
 * `when` (file names of other programs) starts, the service starts `program`. Older
 * rules have all the programs of their games in `when`.
 * @typedef {{ enabled: boolean, name: string, games: string[], when: string[], program: string, args: string, close: boolean }} Companion
 * A game of the library, as far as the rules need it.
 * @typedef {{ process: string, ids?: string[], programs: string[] }} Game
 */

/** The most games and programs one rule waits for, as the service checks. */
export const MAX_WHEN = 32;

/** The rules of the settings' answer, whole. @param {any} settings @returns {Companion[]} */
export const rulesOf = (settings) => (Array.isArray(settings?.games?.companions) ? settings.games.companions : []).filter(isObj)
  .map((/** @type {any} */ r) => ({
    enabled: r.enabled !== false,
    name: String(r.name ?? ''),
    games: (Array.isArray(r.games) ? r.games : []).map(String),
    when: (Array.isArray(r.when) ? r.when : []).map(String),
    program: String(r.program ?? ''),
    args: String(r.args ?? ''),
    close: !!r.close,
  }));

/** The file name of a Windows path. @param {string} path */
export const fileName = (path) => path.split(/[\\/]/).pop() || path;

/** What a rule's program is called: its name, else its file's without the ending. @param {{ name?: string, program: string }} r */
export const titleOf = (r) => r.name || fileName(r.program).replace(/\.(exe|lnk)$/i, '');

/** A path as pasted ("Copy as path" puts quotes around it). @param {string} text */
export const cleanPath = (text) => String(text || '').trim().replace(/^"(.*)"$/, '$1').trim();

/** Whether the service would take `path`: a full path of an .exe or a shortcut on a drive. @param {string} path */
export const isProgramPath = (path) => /^[a-z]:[\\/](?:[^<>"|?*:]*[\\/])?[^<>"|?*:\\/]+\.(?:exe|lnk)$/i.test(path) && path.length <= 512;

/** Whether two rules start the same thing. @param {Companion} a @param {{ program: string, args?: string }} b */
export const sameRule = (a, b) => a.program.toLowerCase() === b.program.toLowerCase() && a.args.trim() === String(b.args ?? '').trim();

/** Whether `name` is one of `list`. @param {string[]} list @param {string} name */
const has = (list, name) => list.some((x) => programKey(x) === programKey(name));

/** Whether `id` means game `g`, one of `all`. @param {string} id @param {Game} g @param {Game[]} all */
const means = (id, g, all) => gameOf(id, all)?.process === g.process;

/** Whether rule `r` names game `g`, one of `all`. @param {Companion} r @param {Game} g @param {Game[]} all */
const names = (r, g, all) => r.games.some((id) => means(id, g, all));

/**
 * Whether rule `r` starts with game `g`, one of `all`: it names the game, or one of
 * its programs by the file name.
 * @param {Companion} r @param {Game} g @param {Game[]} all
 */
export const startsWith = (r, g, all) => names(r, g, all) || r.when.some((w) => has(g.programs, w));

/**
 * The rules with `picked` starting with game `g`, one of `all`, too: a rule that
 * starts that program already gets the game, else a new rule is added. A rule that
 * has the game's programs by their file names (an older one) names the game instead.
 * @param {Companion[]} rules @param {{ program: string, name?: string }} picked @param {Game} g @param {Game[]} all
 * @returns {Companion[]}
 */
export function withGame(rules, picked, g, all) {
  const same = (/** @type {Companion} */ r) => r.program.toLowerCase() === picked.program.toLowerCase();
  const i = Math.max(rules.findIndex((r) => same(r) && startsWith(r, g, all)), rules.findIndex(same));
  if (i < 0) return [...rules, { enabled: true, name: picked.name || '', games: [g.process], when: [], program: picked.program, args: '', close: false }];
  return rules.map((r, j) => (j === i ? {
    ...r,
    enabled: true,
    games: names(r, g, all) ? r.games : [...r.games, g.process],
    when: has(r.when, g.process) ? r.when.filter((w) => !has(g.programs, w)) : r.when,
  } : r));
}

/**
 * The rules with `rule` no longer starting with game `g`, one of `all`; one left
 * without any is gone.
 * @param {Companion[]} rules @param {Companion} rule @param {Game} g @param {Game[]} all
 */
export const withoutGame = (rules, rule, g, all) => rules
  .map((r) => (sameRule(r, rule) ? { ...r, games: r.games.filter((id) => !means(id, g, all)), when: r.when.filter((w) => !has(g.programs, w)) } : r))
  .filter((r) => r.games.length || r.when.length);

/**
 * What a rule starts with after `picked` (programs) were chosen: what it had stays
 * as it was; of the new ones a store's game is named as a game, another program by
 * its file name.
 * @param {{ games: string[], when: string[] }} rule @param {string[]} picked
 * @param {{ process: string, sources?: string[] }[]} known  `GET /api/programs`' games
 */
export function withPicked(rule, picked, known) {
  const installed = (/** @type {string} */ p) => known.some((g) => programKey(g.process) === programKey(p) && (g.sources || []).some((s) => s === 'steam' || s === 'epic'));
  const games = rule.games.filter((g) => has(picked, g));
  const when = rule.when.filter((w) => has(picked, w));
  for (const p of picked) if (!has([...games, ...when], p)) (installed(p) ? games : when).push(p);
  return { games, when };
}

/**
 * What a rule starts with, in names: each game's and program's once. A program
 * beside a game stands for it only where the game's own is in the rule too.
 * @param {{ games: string[], when: string[] }} rule
 * @param {{ process: string, name?: string, others?: string[] }[]} known  `GET /api/programs`' games
 */
export function gameNames({ games, when }, known) {
  const named = when.map((w) => (known.find((g) => has([g.process], w)) || known.find((g) => has(g.others || [], w) && has(when, g.process)))?.name || w);
  return [...new Set([...games.map((id) => gameOf(id, known)?.name || id), ...named])];
}

/** The state of `rule` in `GET /api/games/companions`' rules, or null. @param {any} states @param {Companion} rule */
export const stateOf = (states, rule) => (Array.isArray(states) ? states : []).find((s) => isObj(s) && sameRule(rule, { program: String(s.program), args: s.args })) || null;
