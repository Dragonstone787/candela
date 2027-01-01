// @ts-check
// The points of an own component's group as typed, one "x, y" per line in mm
// (editors/components.js). A line splits at a semicolon, else at spaces, else at its
// comma; a comma within a number is a decimal sign, as many languages write it, so
// "12,5; 40" and "12,5 40" are the point 12.5, 40.

/** One number, with a decimal point or comma. @param {string} part */
const numberOf = (part) => {
  const t = part.trim();
  return /^[-+]?(?:\d+(?:[.,]\d*)?|[.,]\d+)$/.test(t) ? Number(t.replace(',', '.')) : NaN;
};

/**
 * The two numbers of a line, or null for one that can't be read.
 * @param {string} line @returns {[number, number] | null}
 */
function pointOf(line) {
  const t = line.trim();
  const parts = t.includes(';') ? t.split(';')
    : /\s/.test(t) ? t.split(/\s+/).map((p) => p.replace(/^,|,$/g, '')).filter(Boolean)
      : t.split(',');
  if (parts.length !== 2) return null;
  const [x, y] = parts.map(numberOf);
  return Number.isFinite(x) && Number.isFinite(y) ? [x, y] : null;
}

/**
 * The points of `text`, and the numbers (from 1) of the lines that can't be read;
 * empty lines are neither.
 * @param {string} text @returns {{ points: [number, number][], bad: number[] }}
 */
export function readPoints(text) {
  /** @type {[number, number][]} */
  const points = [];
  /** @type {number[]} */
  const bad = [];
  String(text).split('\n').forEach((line, i) => {
    if (!line.trim()) return;
    const p = pointOf(line);
    if (p) points.push(p); else bad.push(i + 1);
  });
  return { points, bad };
}
