// @ts-check
// JSON that makes small diffs: the same data always gives the same text, and one
// changed thing changes one line. Lists and objects are spread over lines until what
// is in them is short enough for one.

const WIDTH = 160;

/** The noise of a 32-bit float ("0.15000000596046448") gone. @param {string} _ @param {unknown} v */
const tidy = (_, v) => (typeof v === 'number' && !Number.isInteger(v) ? Number(v.toPrecision(7)) : v);

/** @param {unknown} data @returns {string} */
export function stable(data) {
  /** @param {any} v @param {string} pad @returns {string} */
  const put = (v, pad) => {
    const short = JSON.stringify(v);
    if (v === null || typeof v !== 'object' || short.length + pad.length <= WIDTH) return short;
    const list = Array.isArray(v);
    // Long lists of numbers (LED places) are data, not text to read: several to a line.
    if (list && v.every((x) => !x || typeof x !== 'object' || (Array.isArray(x) && x.every((y) => typeof y === 'number')))) {
      const lines = [''];
      for (const x of v) {
        const one = JSON.stringify(x);
        if (lines[lines.length - 1].length + one.length > WIDTH) lines.push('');
        lines[lines.length - 1] += `${one},`;
      }
      return `[\n${lines.join('\n').slice(0, -1)}\n]`;
    }
    const inner = `${pad} `;
    const parts = list ? v.map((x) => inner + put(x, inner)) : Object.entries(v).map(([k, x]) => `${inner}${JSON.stringify(k)}:${put(x, inner)}`);
    return `${list ? '[' : '{'}\n${parts.join(',\n')}\n${pad}${list ? ']' : '}'}`;
  };
  return `${put(JSON.parse(JSON.stringify(data, tidy)), '')}\n`;
}
