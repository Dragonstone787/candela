// @ts-check
// The colour of a temperature: one continuous scale from cool to hot, the same
// for every part of a graphics card (the thermal map, the readings, the legend).
//
// One scale in °C for all parts, because it is a thermometer and not a verdict:
// a core at 70 °C, a memory chip at 70 °C and a voltage regulator at 70 °C are as
// warm as each other, and on the map they sit side by side. Whether that is a lot
// for the part is another question (regulators and memory stand more than the
// core), which the number's own warning colour answers, from the part's limits.
//
// The five anchors are colours of css/tokens.css (`--heat-1` to `--heat-5`), set
// for light and dark. They get steadily darker (on dark: lighter) from the
// middle on and go from blue through sand to red, so temperatures 20 °C apart
// stay apart for people who don't see red and green, or blue and yellow, as others do.

/** The anchors' temperatures, °C: below the first and above the last the colour stays. */
export const HEAT_AT = [30, 45, 60, 75, 90];

/** @param {unknown} c @returns {c is number} */
const num = (c) => typeof c === 'number' && Number.isFinite(c);

/**
 * A temperature's colour, as a CSS value made of the anchors; '' without one.
 * @param {number | null | undefined} c
 */
export function heatColour(c) {
  if (!num(c)) return '';
  const last = HEAT_AT.length - 1;
  if (c <= HEAT_AT[0]) return 'var(--heat-1)';
  if (c >= HEAT_AT[last]) return `var(--heat-${last + 1})`;
  let i = 0;
  while (c >= HEAT_AT[i + 1]) i++;
  const share = Math.round(((c - HEAT_AT[i]) / (HEAT_AT[i + 1] - HEAT_AT[i])) * 100);
  return share === 0 ? `var(--heat-${i + 1})` : `color-mix(in oklab, var(--heat-${i + 2}) ${share}%, var(--heat-${i + 1}))`;
}

/**
 * The colour as an inline style that sets `--heat` (for `.style`), which the
 * sheets draw with; '' without a temperature, so a part stays plain.
 * @param {number | null | undefined} c
 */
export const heatStyle = (c) => (num(c) ? `--heat: ${heatColour(c)}` : '');

/** The bars' range, °C: an empty bar at room temperature, a full one where every part is too hot. */
const BAR = [20, 100];
/**
 * How far a temperature's bar is filled, 0 to 1.
 * @param {number | null | undefined} c
 */
export const heatPart = (c) => (num(c) ? Math.min(1, Math.max(0, (c - BAR[0]) / (BAR[1] - BAR[0]))) : 0);
