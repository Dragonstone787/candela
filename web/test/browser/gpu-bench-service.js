// Made-up answers of `GET /api/gpu-bench` for a ROG Astral RTX 5090, shaped as the
// service sends them (the API page “GPU benchmark”), and the benchmark's
// moments: nothing measured yet, results of two benchmarks, its own benchmark
// running, a program waiting for its user and being recorded. The numbers are invented.

import { samples, since } from './gpu-run.js';

const HOUR = 3_600_000;
/** 25 December 2026, 21:40 in the browser's time zone. */
export const NOW = new Date(2026, 11, 25, 21, 40).getTime();

/** What "End with" of a search can be (`end_with` of `GET /api/gpu-tune`). */
export const END_WITH = [
  { id: 'q2rtx', name: 'Quake II RTX', found: true },
  { id: 'furmark2', name: 'FurMark 2', found: true },
  { id: '3dmark', name: '3DMark', found: true },
];

/** The programs the service knows, those of `found` on this PC. @param {string[]} [found] */
export const programs = (found = ['furmark2', '3dmark']) => [
  ['furmark2', 'FurMark 2', 'itself', 'https://www.geeks3d.com/furmark/'],
  ['3dmark', '3DMark', 'you', 'https://www.3dmark.com/'],
  ['superposition', 'Unigine Superposition', 'you', 'https://benchmark.unigine.com/superposition'],
  ['heaven', 'Unigine Heaven', 'you', 'https://benchmark.unigine.com/heaven'],
  ['valley', 'Unigine Valley', 'you', 'https://benchmark.unigine.com/valley'],
  ['cinebench', 'Cinebench', 'you', 'https://www.maxon.net/cinebench'],
  ['q2rtx', 'Quake II RTX', 'you', 'https://store.steampowered.com/app/1089130/'],
].map(([id, name, mode, website]) => ({ id, name, found: found.includes(id), mode, website, picture: null }));

const PARTS = [
  ['render', 'Rendering', 402.6, 'fps', 1], ['memory', 'Memory', 1561.2, 'GB/s', 0.74],
  ['rays', 'Ray tracing', 318.4, 'fps', 1.03], ['compute', 'Computing', 118.7, 'TFLOPS', 0.97],
];

/** A result of Candela's own benchmark. @param {string} card @param {number} hours ago @param {object} values @param {{ clock: number, watts: number, volt: number, temp: number }} x @param {object} [over] */
function own(card, hours, values, { clock, watts, volt, temp }, over = {}) {
  const f = clock / 2715;
  const score = Math.round(21840 * f);
  return {
    id: `own-${hours}`, at: NOW - hours * HOUR, card, card_name: 'NVIDIA GeForce RTX 5090', kind: 'candela', program: null, version: 1, driver: '610.74', name: '', values, state: 'done', why: null, score,
    parts: PARTS.map(([id, name, value, unit, p]) => ({ id, name, value: id === 'memory' ? value : Math.round(Number(value) * f * 10) / 10, unit, power_w: Math.round(watts * Number(p) * 10) / 10 })),
    fps: Math.round(4026 * f) / 10, low_1: null, seconds: 48, power_w: watts, score_per_w: Math.round((score / watts) * 100) / 100,
    clock_mhz: clock, volt_mv: volt, temp_c: temp, hotspot_c: null, vram_c: temp + 8, pin_a: Math.round((watts / 12 / 6) * 11.2) / 10, limited: watts > 560, energy_wh: Math.round((watts * 48) / 36) / 100, ...over,
  };
}
/** A result of FurMark 2. @param {string} card @param {number} hours @param {object} values @param {{ clock: number, watts: number, volt: number, temp: number, fps: number, low: number }} x */
const furmark = (card, hours, values, { fps, low, ...x }) => own(card, hours, values, x, {
  id: `fur-${hours}`, kind: 'program', program: { id: 'furmark2', name: 'FurMark 2', version: '2.12.0' }, score: null, score_per_w: null, parts: [], fps, low_1: low, seconds: 56,
});

const STOCK = { kind: 'stock', name: null, text: '' };
const EFFICIENT = { kind: 'tuning', name: 'Efficient', text: '+180 MHz · 2820 MHz' };

/** Results as they are after an evening of undervolting. @param {string} card */
export const results = (card) => [
  own(card, 1, EFFICIENT, { clock: 2745, watts: 431.2, volt: 915, temp: 59 }),
  furmark(card, 2, EFFICIENT, { clock: 2610, watts: 482.6, volt: 880, temp: 62, fps: 412.6, low: 388.1 }),
  own(card, 5, { kind: 'preset', name: 'Quiet evening', text: '450 W · −50 mV' }, { clock: 2580, watts: 398.4, volt: 893, temp: 56 }),
  own(card, 27, STOCK, { clock: 2715, watts: 574.8, volt: 1032, temp: 67 }, { name: 'Before the undervolt' }),
  furmark(card, 28, STOCK, { clock: 2415, watts: 597.9, volt: 978, temp: 71, fps: 396.2, low: 371.5 }),
  own(card, 29, { kind: 'manual', name: null, text: '+345 MHz' }, { clock: 2910, watts: 583, volt: 1040, temp: 68 }, {
    state: 'failed', why: 'the card computed a wrong result: rendered picture: 1 word wrong from word 2830417, bits 00000200', score: null, score_per_w: null, parts: [], fps: null, seconds: 0, energy_wh: null,
  }),
  { ...own(card, 30, STOCK, { clock: 2718, watts: 571.2, volt: 1031, temp: 66 }), state: 'stopped', score: null, score_per_w: null, seconds: 24, parts: own(card, 30, STOCK, { clock: 2718, watts: 571.2, volt: 1031, temp: 66 }).parts.slice(0, 2) },
];

/** `GET /api/gpu-bench`. @param {string} card @param {object} [over] */
export const bench = (card, over = {}) => ({
  cards: [{ id: card, name: 'NVIDIA GeForce RTX 5090', can: true, why: null }], seconds: 96, running: null, programs: programs(), results: results(card), ...over,
});

/** The readings of a run of Candela's own, as `GET /api/gpu-test/samples` has them. */
export const READINGS = samples([{ kind: 'result', text: '+180 MHz · 2820 MHz', state: 'now', offset: 180, steps: ['warm_up', 'frames_144', 'memory', 'heavy'], each: 17 }]);
/** That answer. @param {{ query?: URLSearchParams }} c */
export const readings = (c) => since(READINGS, Number(c.query?.get('since') ?? 0));

/** The run going on. @param {string} card @param {object} [over] */
export const running = (card, over = {}) => ({
  id: READINGS.run, card, kind: 'candela', program: null, state: 'running', part: 'rays', part_name: 'Ray tracing', elapsed_s: 68, total_s: 97,
  live: { fps: 321.8, power_w: 438.2, clock_mhz: 2745, temp_c: 59 }, ...over,
});

/** The run of a program in one of its two moments; the service names it by its id. @param {string} card @param {'waiting' | 'recording'} state @param {string} [program] */
export const program = (card, state, program = '3dmark') => running(card, {
  kind: 'program', program, state, part: null, part_name: null, elapsed_s: state === 'waiting' ? 12 : 74, total_s: null,
  live: state === 'waiting' ? { fps: null, power_w: 38.4, clock_mhz: 1140, temp_c: 41 } : { fps: 187.4, power_w: 452.9, clock_mhz: 2730, temp_c: 61 },
});

/** The tab's moments for pictures (a helper outside the repository adds them to its scenes). */
export function scenes({ api, ID }) {
  const at = (over, more = {}) => ({ path: `performance/${ID}/bench`, api: () => api({ '/api/gpu-bench': bench(ID, over), ...more }) });
  return {
    'bench-results': at({}),
    'bench-first': at({ results: [], programs: programs([]) }),
    'bench-running': at({ running: running(ID) }, { '/api/gpu-test/samples': readings }),
    'bench-waiting': at({ running: program(ID, 'waiting') }),
    'bench-recording': at({ running: program(ID, 'recording') }, { '/api/gpu-test/samples': readings }),
    'bench-program': at({ results: results(ID).filter((r) => r.kind === 'program') }),
    'bench-many': at({ programs: programs(['furmark2', '3dmark', 'superposition', 'heaven', 'cinebench', 'q2rtx']) }),
    'bench-cant': at({ cards: [{ id: ID, name: 'NVIDIA GeForce RTX 5090', can: false, why: 'Vulkan isn\'t installed on this PC' }] }),
  };
}
