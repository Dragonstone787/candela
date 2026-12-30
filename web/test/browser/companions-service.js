// The pretend service of the tests of programs that start with a game
// (companions.test.js): a Windows PC with three games, a Start menu, and the rules
// kept as `PATCH /api/settings` sends them.
import { reply } from './harness.js';
import { pretend } from './site-service.js';

export const TRACKIR = 'C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\NaturalPoint\\TrackIR 5.lnk';
export const OBS = 'C:\\Program Files\\obs-studio\\bin\\64bit\\obs64.exe';

/** A rule of games. @param {string} program @param {string[]} games @param {any} [more] */
export const rule = (program, games, more = {}) => ({ enabled: true, name: '', games, when: [], program, args: '', close: false, ...more });

/** @param {string} process @param {string} name @param {any} [more] */
const game = (process, name, more = {}) => ({ process, name, sources: ['steam'], steam_app: null, icon: null, running: false, others: [], ...more });

export const GAMES = [
  game('launcher.exe', 'War Thunder', { others: ['aces.exe'] }),
  game('StarCitizen.exe', 'Star Citizen', { sources: ['epic'] }),
  game('eldenring.exe', 'ELDEN RING'),
];

/**
 * @param {{ rules?: any[], states?: Record<string, any>, thisPc?: boolean, platform?: string, refuse?: string }} [o]
 *   `states`: what became of a program, by its path (the others wait); `refuse`: why every save fails.
 */
export function companions({ rules = [], states = {}, thisPc = true, platform = 'windows', refuse = '' } = {}) {
  const first = /** @type {any} */ (pretend());
  const s = { rules, states, refuse };
  /** @type {any[]} */
  const patches = [];
  const api = pretend({
    '/api/status': (/** @type {any} */ req) => ({ ...(typeof first['/api/status'] === 'function' ? first['/api/status'](req) : first['/api/status']), this_pc: thisPc, platform }),
    '/api/games/catalog': { games: [] },
    '/api/programs': { front: null, running: ['discord.exe'], games: GAMES },
    '/api/programs/start-menu': { programs: [
      { name: 'Discord', path: 'C:\\Users\\Jo\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\Discord Inc\\Discord.lnk', folder: 'Discord Inc' },
      { name: 'OBS Studio (64bit)', path: 'C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\OBS Studio\\OBS Studio (64bit).lnk', folder: 'OBS Studio' },
      { name: 'TrackIR 5', path: TRACKIR, folder: 'NaturalPoint' },
    ] },
    '/api/games/companions': () => ({ rules: s.rules.map((r) => ({ program: r.program, args: r.args, state: r.enabled ? 'waiting' : 'off', ...(r.enabled ? s.states[r.program] : null) })) }),
    '/api/settings': (/** @type {{ method: string, body: any }} */ { method, body }) => {
      if (method !== 'PATCH') return { games: { auto_profiles: [], ...(thisPc ? { companions: s.rules } : {}) } };
      patches.push(body);
      if (s.refuse) return reply(400, { error: s.refuse });
      s.rules = body.games.companions;
      return { ok: true };
    },
  });
  return { api, s, patches };
}
