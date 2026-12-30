// A made-up search and stability test on a ROG Astral RTX 5090, as the service
// answers them while they run: `GET /api/gpu-test/samples` (a point a second, with
// what was on the card then) and the coverage cells made of the same seconds. The
// numbers are invented, on a voltage and clock curve like such a card's: at stock it
// reaches 2,820 MHz at 1,045 mV and less at its power limit; each offset reaches the
// same clocks with less voltage. No random numbers: every run gives the same answer.

const TOP = 2820;
/** The stock curve: the clock at a voltage. @param {number} mv */
const curve = (mv) => (mv <= 800 ? 1900 + (mv - 700) * 3 : 2200 + (mv - 800) * 2.53);
/** The voltage a clock needs with an offset. @param {number} mhz @param {number} offset */
const needs = (mhz, offset) => 800 + (mhz - offset - 2200) / 2.53;
/** Some unevenness, the same every time: -1 to 1. @param {number} i */
const wobble = (i) => Math.sin(i * 1.7) * 0.6 + Math.sin(i * 0.37 + 1) * 0.4;

/** What a step does to the card: how much of the time it works, and at stock how far its power holds the clock down. */
const STEPS = /** @type {const} */ ({
  warm_up: { load: 92, power: 470, down: 40 },
  frames_60: { load: 62, power: 330, down: 0 },
  frames_144: { load: 97, power: 505, down: 60 },
  heavy: { load: 99, power: 560, down: 130 },
  power: { load: 99, power: 598, down: 230 },
  memory: { load: 88, power: 410, down: 15 },
});

/** @typedef {{ kind: 'stock' | 'try' | 'confirm' | 'result', text: string, state: 'now' | 'held' | 'failed' | 'stopped', offset: number, steps: (keyof typeof STEPS)[], each: number }} Part */

/** A search for lower voltage: stock, four offsets, the last too high, one between. @type {Part[]} */
export const SEARCH = [
  { kind: 'stock', text: 'Stock', state: 'held', offset: 0, steps: ['warm_up', 'frames_60', 'heavy', 'power'], each: 25 },
  { kind: 'try', text: '+60 MHz · 2820 MHz', state: 'held', offset: 60, steps: ['frames_144', 'heavy', 'power'], each: 20 },
  { kind: 'try', text: '+120 MHz · 2820 MHz', state: 'held', offset: 120, steps: ['frames_144', 'heavy', 'power'], each: 20 },
  { kind: 'try', text: '+240 MHz · 2820 MHz', state: 'failed', offset: 240, steps: ['frames_144', 'heavy'], each: 13 },
  { kind: 'try', text: '+180 MHz · 2820 MHz', state: 'now', offset: 180, steps: ['frames_144', 'heavy', 'power'], each: 18 },
];

/** A long search, as they mostly are: stock and fourteen values, coarse steps up to one that fails, then finer ones. @type {Part[]} */
export const LONG = [
  SEARCH[0],
  ...[45, 90, 135, 180, 225, 270].map((offset, i) => /** @type {Part} */ ({ kind: 'try', text: `+${offset} MHz · 2820 MHz`, state: i === 5 ? 'failed' : 'held', offset, steps: ['frames_144', 'heavy', 'power'], each: 18 })),
  ...[255, 240, 230, 220, 215, 210].map((offset, i) => /** @type {Part} */ ({ kind: 'try', text: `+${offset} MHz · 2820 MHz · memory +500 MHz`, state: i < 3 ? 'failed' : 'held', offset, steps: ['frames_144', 'heavy', 'power'], each: 18 })),
  { kind: 'confirm', text: '+195 MHz · 2820 MHz · memory +500 MHz', state: 'now', offset: 195, steps: ['heavy', 'power'], each: 60 },
];

/**
 * A run's points and groups, as `GET /api/gpu-test/samples` sends them.
 * @param {Part[]} [parts]
 * @param {{ from?: number, volts?: boolean, pins?: boolean, run?: string, card?: string }} [opts]  `volts`: whether the card reads its voltage out
 */
export function samples(parts = SEARCH, { from = 1766700000000, volts = true, pins = true, run = '20251225-220000-000', card = 'astral8' } = {}) {
  /** @type {any[]} */
  const points = [];
  let at = from;
  let i = 0;
  let temp = 45;
  const push = (/** @type {object} */ p) => { points.push(p); at += 1000; i++; };
  parts.forEach((part, group) => {
    // Between two parts the card rests while the values are written.
    for (let k = 0; k < 4; k++) {
      temp += (46 - temp) * 0.1;
      push({ at, clock_mhz: k % 2 ? 1140 : 585, volt_mv: volts ? 812.5 : null, power_w: 62 + k, temp_c: Math.round(temp), hotspot_c: Math.round(temp + 7), vram_c: Math.round(temp + 6), pin_a: pins ? 0.9 : null, load_pct: 2, step: null, group: points.length ? null : group });
    }
    for (const step of part.steps) {
      const s = STEPS[step];
      for (let k = 0; k < part.each; k++) {
        const w = wobble(i);
        // Less voltage for the same clock costs less power, so the limit holds it down less.
        const saved = part.offset * 0.42;
        const down = Math.max(0, s.down - part.offset * 0.55 + w * 14);
        const mhz = Math.min(TOP, Math.round((TOP - down) / 15) * 15);
        const mv = Math.round(needs(mhz, part.offset) / 5) * 5 + (w > 0.4 ? 5 : 0);
        const power = step === 'power' ? 596 - Math.max(0, saved - 40) + w * 3 : s.power - saved + w * 9;
        const goal = 34 + power / 17;
        temp += (goal - temp) * 0.12;
        push({
          at, clock_mhz: mhz, volt_mv: volts ? mv : null, power_w: Math.round(power * 10) / 10, temp_c: Math.round(temp), hotspot_c: Math.round(temp + power / 48),
          vram_c: Math.round(temp + 5 + (step === 'memory' ? 6 : 0)), pin_a: pins ? Math.round((power / 11.9 / 6 + 0.35 + w * 0.1) * 100) / 100 : null, load_pct: Math.round(s.load + w), step, group,
        });
      }
    }
  });
  return {
    run, card, power_limit_w: 600, pin_rating_a: pins ? 9.5 : null, points,
    groups: parts.map(({ kind, text, state }, id) => ({ id, kind, text, state })), next: points.length ? points[points.length - 1].at + 1 : from,
  };
}

/** `answer` with only the points from `since` on, as the service leaves out what a page has. @param {ReturnType<typeof samples>} answer @param {number} since */
export const since = (answer, since) => ({ ...answer, points: answer.points.filter((p) => p.at >= since) });

/**
 * The coverage cells the service makes of the same seconds: 15 MHz by 12.5 mV, by their lower edges.
 * @param {ReturnType<typeof samples>} answer
 */
export function coverageOf(answer) {
  /** @type {Map<string, any>} */
  const cells = new Map();
  for (const p of answer.points) {
    const clock = Math.floor(p.clock_mhz / 15) * 15;
    const volt = p.volt_mv == null ? null : Math.floor(p.volt_mv / 12.5) * 12.5;
    const c = cells.get(`${clock}/${volt}`) ?? { busy_seconds: 0, clock_mhz: clock, errors: 0, max_temp_c: 0, samples: 0, seconds: 0, volt_mv: volt };
    c.seconds++;
    c.samples++;
    if (p.load_pct >= 50) c.busy_seconds++;
    c.max_temp_c = Math.max(c.max_temp_c, p.temp_c);
    if (p.group != null && answer.groups[p.group].state === 'failed' && p === answer.points.filter((q) => q.group === p.group).pop()) c.errors++;
    cells.set(`${clock}/${volt}`, c);
  }
  return [...cells.values()].sort((a, b) => a.clock_mhz - b.clock_mhz || (a.volt_mv ?? 0) - (b.volt_mv ?? 0));
}

/** The stock curve's clock at a voltage, for a test to check what is drawn. */
export const stockClock = curve;
