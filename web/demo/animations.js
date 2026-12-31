// @ts-check
// The demo's answers for animations, effects from a game's values and the games that
// light through a maker's program (docs/develop/api/animations.md, games.md, packs.md):
// the library, trying something on the lights, a game's names, and packs with games in
// them. service.js runs them before its other routes.

import { KNOWN_MOTIONS } from '../js/lib/animations.js';
import { MAKER_GAMES, fullName, makerStates, makerValues } from './match.js';
import { cs2Entry } from './match.js';
import { PRESETS } from './presets.js';

/** @typedef {import('./service.js').DemoService} DemoService */
/** @typedef {import('./service.js').Request} Request */

const at = (/** @type {string} */ path) => new RegExp(`^${path.replaceAll('{}', '([^/]+)')}$`);

/** The most own animations and areas kept. */
const MOST = 128;

/** Whether the demo has the presets' file (data/animations.json); asking for one it lacks shows an error. */
const PRESETS_FILE = false;

/** The presets: the presets' file when the demo has it, else the stand-in ones. @param {DemoService} s */
async function presetsOf(s) {
  if (!s.presets && !PRESETS_FILE) s.presets = PRESETS;
  if (!s.presets) {
    try {
      const got = await s.load('animations.json');
      const list = Array.isArray(got) ? got : got?.presets;
      s.presets = Array.isArray(list) && list.length ? list : PRESETS;
    } catch { s.presets = PRESETS; }
  }
  return s.presets;
}

/** CS2's template, for its entry in the games. @param {DemoService} s */
async function cs2Template(s) {
  const t = await s.file('/api/adapters/templates');
  return t?.templates?.find((/** @type {any} */ x) => x.id === 'cs2');
}

/** A maker's game as `GET /api/games` lists it. @param {typeof MAKER_GAMES[number]} g @param {number} t */
function makerEntry(g, t) {
  const values = { ...makerValues(t), ...makerStates(t) };
  const mine = Object.fromEntries(Object.entries(values).filter(([k]) => k.startsWith(`${g.id}.`)));
  return {
    id: g.id, name: g.name, kind: 'maker', source: 'maker', maker: g.maker,
    signals: g.names.filter((n) => n.kind !== 'event').map((n) => ({ name: fullName(g.id, n.name), description: n.label, unit: '', range: n.range ?? [0, 1] })),
    events: g.names.filter((n) => n.kind !== 'value').map((n) => ({ name: fullName(g.id, n.name), description: n.label, ...(n.kind === 'state' ? { state: fullName(g.id, n.name) } : {}) })),
    status: { running: true, in_match: true, detail: null },
    values: mine,
  };
}

/** Whether the maker's kind is switched on in the settings. @param {DemoService} s @param {string} maker */
const makerOn = (s, maker) => s.state.settings?.games?.[maker]?.enabled !== false;

/** @type {[string, RegExp, (this: DemoService, r: Request) => any][]} */
export const GAME_EFFECT_ROUTES = [
  ['GET', at('/api/effects'), async function () {
    const d = await this.file('/api/effects');
    d.reactions = [...d.reactions, {
      kind: 'animation', name: 'Animation', description: 'Your own animation, made of tracks.',
      example: { type: 'animation', duration_ms: 1200, tracks: [{ motion: 'flash', colors: ['#ffffff'] }] }, params: [],
    }];
    d.motions = KNOWN_MOTIONS.map(({ defaults: _d, ...m }) => m);
    return d;
  }],
  ['GET', at('/api/lighting/animations'), async function () {
    return { presets: await presetsOf(this), own: this.state.animations?.own ?? [], areas: this.state.animations?.areas ?? [] };
  }],
  ['PUT', at('/api/lighting/animations'), async function ({ body }) {
    const own = Array.isArray(body.own) ? body.own : this.state.animations?.own ?? [];
    const areas = Array.isArray(body.areas) ? body.areas : this.state.animations?.areas ?? [];
    if (own.length > MOST || areas.length > MOST) throw this.refuse(400, `at most ${MOST} animations and ${MOST} areas`);
    this.state.animations = { own, areas };
    this.changed();
    return { presets: await presetsOf(this), own, areas };
  }],
  ['POST', at('/api/lighting/animations/try'), function ({ body }) {
    this.lights?.tryOut(body);
    return { ok: true };
  }],
  ['GET', at('/api/games/catalog'), async function () {
    const d = await this.file('/api/games/catalog');
    for (const g of d.games) if (g.id === 'cs2') Object.assign(g, { source: 'adapter', installed: true });
    return d;
  }],
  ['GET', at('/api/games'), async function () {
    const d = await this.file('/api/games');
    const { flying } = await import('./game.js');
    for (const g of d.games) flying(g, this.now());
    const t = this.now(), cs2 = await cs2Template(this);
    if (cs2) d.games.push(cs2Entry(cs2, t));
    for (const g of MAKER_GAMES) d.games.push(makerEntry(g, t));
    return { ...d, recent_events: this.happened };
  }],
  ['GET', at('/api/adapters'), async function () {
    const d = await this.file('/api/adapters');
    const { flying } = await import('./game.js');
    for (const g of d.adapters) flying(g, this.now());
    const cs2 = await cs2Template(this);
    if (cs2) {
      const e = cs2Entry(cs2, this.now());
      d.adapters.push({
        id: 'cs2', name: e.name, builtin: false, enabled: true, error: null, template: 'cs2', type: 'http_push', process: 'cs2.exe',
        push_url: '/api/push/cs2', push_token: 'demo-token-not-real', signals: e.signals, events: e.events, diagnostics: e.diagnostics, file: 'cs2.json',
      });
    }
    return d;
  }],
  ['GET', at('/api/games/{}/names'), function ({ id }) {
    const g = MAKER_GAMES.find((x) => x.id === id[0]);
    if (!g) throw this.refuse(404, `${id[0]} is no game that lights through a maker's program`);
    const states = makerStates(this.now()), taken = new Set((this.scene.reactions ?? []).map((/** @type {any} */ r) => r.event));
    return {
      maker: g.maker, calls_itself: g.calls, seen: new Date((this.opened - 3600) * 1000).toISOString(), sends: g.sends,
      names: g.names.map((n) => {
        const full = fullName(g.id, n.name);
        return {
          name: n.name, event: full, label: n.label, kind: n.kind, heard: n.heard, on: (states[full] ?? 0) > 0 || (this.lights?.effects.states[full] ?? 0) > (this.lights?.time ?? 0),
          under: !!n.under, ...(n.range ? { range: n.range } : {}), ...(n.animation ? { animation: n.animation } : {}), ...(taken.has(full) ? {} : {}),
        };
      }),
    };
  }],
  ['POST', at('/api/games/{}/names/try'), function ({ id, body }) {
    const g = MAKER_GAMES.find((x) => x.id === id[0]);
    const n = g?.names.find((x) => x.name === body.name);
    if (!g || !n) throw this.refuse(404, 'there is no such name');
    const full = fullName(g.id, n.name);
    this.lights?.effects.tryName(full, this.lights.time, (this.scene.reactions ?? []).some((/** @type {any} */ r) => r.event === full));
    this.event(full);
    return { ok: true };
  }],
  ['GET', at('/api/chroma'), async function () {
    const d = await this.file('/api/chroma');
    for (const m of ['corsair', 'steelseries', 'asus']) if (d.sources?.[m]) Object.assign(d.sources[m], { enabled: makerOn(this, m), listening: makerOn(this, m) });
    return d;
  }],
  ['POST', at('/api/packs/export'), function ({ body }) {
    const pack = { format: body.games?.length || body.animations?.length || body.areas?.length ? 2 : 1, name: body.name ?? '', author: body.author ?? '',
      screens: [], looks: body.looks ?? [], games: body.games ?? [], animations: body.animations ?? [], areas: body.areas ?? [] };
    return { type: 'application/octet-stream', headers: { 'x-candela-signature': 'DEMO-7Q2K' }, body: JSON.stringify(pack) };
  }],
  ['POST', at('/api/packs/read'), function ({ body }) {
    let pack;
    try { pack = JSON.parse(String(body.file ?? '')); } catch { throw this.refuse(400, 'this is no pack Candela can read'); }
    const games = (pack.games ?? []).slice(0, 16).map((/** @type {any} */ g) => ({ ...g, effects: g.effects ?? [], reactions: g.reactions ?? [] }));
    return { format: pack.format ?? 1, name: pack.name ?? '', author: pack.author ?? '', screens: [], looks: pack.looks ?? [], games, animations: (pack.animations ?? []).slice(0, 64), areas: (pack.areas ?? []).slice(0, 64), signature: { is: 'own', code: 'DEMO-7Q2K' } };
  }],
  ['POST', at('/api/packs/add'), function () { return { screens: [] }; }],
];
