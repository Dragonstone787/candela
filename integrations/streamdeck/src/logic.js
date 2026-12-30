// What the keys do and show, without the Stream Deck or the network: the
// request a key or a dial sends to Candela, and the picture a key shows.

/** The cooling profiles, as Candela names them. */
export const COOLING = [
  ['quiet', 'Quiet'],
  ['balanced', 'Balanced'],
  ['performance', 'Performance'],
];

/** How much one step of a dial changes the brightness, in percent. */
export const DIAL_STEP = 5;

/** The kinds of keys, by the action's id in manifest.json. */
export const KINDS = {
  'com.candela.lighting': 'lighting',
  'com.candela.brightness': 'brightness',
  'com.candela.profile': 'profile',
  'com.candela.cooling': 'cooling',
  'com.candela.value': 'value',
};

const pct = (v) => Math.max(0, Math.min(100, Math.round(Number(v) || 0)));

/**
 * The `POST /api/quick` body for a key press, or null when the key only shows
 * something (a value) or has nothing to do yet (no profile chosen).
 * @param {string} kind
 * @param {Record<string, any>} [settings]  The key's settings, from its property inspector.
 */
export function pressAction(kind, settings = {}) {
  switch (kind) {
    case 'lighting':
      if (settings.mode === 'on') return { action: 'lighting_on' };
      if (settings.mode === 'off') return { action: 'lighting_off' };
      return { action: 'lighting_toggle' };
    case 'brightness':
      if (settings.mode === 'down') return { action: 'brightness_down' };
      if (settings.mode === 'set') {
        const v = pct(settings.value ?? 50);
        return v === 0 ? { action: 'lighting_off' } : { action: 'brightness', value: v / 100 };
      }
      return { action: 'brightness_up' };
    case 'profile':
      if (settings.mode === 'previous') return { action: 'profile_previous' };
      if (settings.mode === 'pick') return settings.name ? { action: 'profile', name: String(settings.name) } : null;
      return { action: 'profile_next' };
    case 'cooling': {
      const p = COOLING.find(([id]) => id === settings.preset);
      return p ? { action: 'cooling', preset: p[0] } : { action: 'cooling_cycle' };
    }
    default:
      return null;
  }
}

/**
 * What turning a dial `ticks` steps asks for (negative: down), from the
 * brightness now (0 to 1); null when it doesn't change.
 * @param {number} brightness
 * @param {number} ticks
 */
export function dialAction(brightness, ticks) {
  const now = pct((Number(brightness) || 0) * 100);
  const next = pct(now + ticks * DIAL_STEP);
  if (next === now) return null;
  return next === 0 ? { action: 'lighting_off' } : { action: 'brightness', value: next / 100 };
}

/**
 * @typedef {object} Face
 * @property {string} label  The small line at the top ("Lighting", "CPU").
 * @property {string} text  The big text ("On", "60 %", "Gaming").
 * @property {number | null} bar  A bar along the bottom, 0 to 100, or none.
 * @property {boolean} lit  Whether the key shows something that is on (its accent).
 * @property {boolean} dim  Whether there is nothing to show (Candela isn't running).
 */

/**
 * What a key shows, from Candela's answer (`GET /api/quick`; null while Candela
 * can't be reached).
 * @param {string} kind
 * @param {Record<string, any>} settings
 * @param {any} view  `GET /api/quick`, with `sensors` for value keys.
 * @returns {Face}
 */
export function face(kind, settings, view) {
  const away = { bar: null, lit: false, dim: true };
  const label = LABELS[kind] || 'Candela';
  if (!view) return { label: kind === 'value' ? valueLabel(settings, null) : label, text: 'Not running', ...away };
  const brightness = pct((Number(view.brightness) || 0) * 100);
  switch (kind) {
    case 'lighting':
      return { label, text: view.lighting ? 'On' : 'Off', bar: view.lighting ? brightness : null, lit: !!view.lighting, dim: false };
    case 'brightness':
      return { label, text: view.lighting ? `${brightness} %` : 'Off', bar: brightness, lit: !!view.lighting, dim: false };
    case 'profile': {
      const running = String(view.profile || '');
      if (settings.mode === 'pick') {
        const name = String(settings.name || '');
        return { label: running === name && name ? 'Profile · on' : 'Profile', text: name || 'Choose one', bar: null, lit: !!name && running === name, dim: !name };
      }
      return { label: settings.mode === 'previous' ? 'Profile ‹' : 'Profile ›', text: running || '–', bar: null, lit: false, dim: false };
    }
    case 'cooling': {
      const now = view.cooling;
      const picked = COOLING.find(([id]) => id === settings.preset);
      // A key for one cooling profile shows that one, lit while it runs.
      if (picked) {
        const on = picked[0] === now;
        return { label: on ? 'Cooling · on' : 'Cooling', text: picked[1], bar: null, lit: on, dim: !now };
      }
      const text = now === 'custom' ? 'Custom' : COOLING.find(([id]) => id === now)?.[1] || (now ? String(now) : 'No fans');
      return { label: 'Cooling', text, bar: null, lit: false, dim: !now };
    }
    case 'value': {
      const name = String(settings.sensor || 'cpu.temp');
      const s = (Array.isArray(view.sensors) ? view.sensors : []).find((x) => x?.name === name);
      return { label: valueLabel(settings, s), text: s && s.value != null ? String(s.text || s.value) : '–', bar: null, lit: false, dim: !s || s.value == null };
    }
    default:
      return { label, text: '', ...away };
  }
}

const LABELS = { lighting: 'Lighting', brightness: 'Brightness', profile: 'Profile', cooling: 'Cooling', value: 'Value' };

/** Short names of the common values, for while Candela can't be asked. */
const SHORT = { 'cpu.temp': 'CPU', 'gpu.temp': 'GPU', coolant: 'Coolant', 'cpu.load': 'CPU load', 'gpu.load': 'GPU load' };

/** A value key's label: its own (set in its settings), else Candela's ("CPU"). */
function valueLabel(settings, shown) {
  const own = String(settings?.label || '').trim();
  if (own) return own;
  const name = String(settings?.sensor || 'cpu.temp');
  return shown?.label ? String(shown.label) : SHORT[name] || name;
}

/**
 * The sensors the value keys show now, for `GET /api/quick?sensors=`.
 * @param {Iterable<{ kind: string, settings: Record<string, any> }>} keys
 */
export function wantedSensors(keys) {
  const out = new Set();
  for (const k of keys) if (k.kind === 'value') out.add(String(k.settings?.sensor || 'cpu.temp'));
  return [...out].slice(0, 32);
}

/** Text for SVG. */
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);

/** Average glyph widths of a bold sans-serif, per pixel of font size, kept on
 * the wide side so text fits whatever font Stream Deck draws with. */
const PER_TEXT = 0.62;
const PER_CAPS = 0.7;
const FONT = 'Segoe UI, Arial, sans-serif';

/**
 * A line of text that fits `width` pixels: its size (from `max` down to `min`),
 * and the text, shortened with "…" when even `min` is too wide.
 */
export function fit(text, width, max, min, per = PER_TEXT) {
  const t = String(text);
  const size = Math.max(min, Math.min(max, Math.floor(width / Math.max(1, t.length * per))));
  const room = Math.max(1, Math.floor(width / (size * per)));
  return { size, text: t.length > room ? `${t.slice(0, Math.max(1, room - 1)).trimEnd()}…` : t };
}

/**
 * The big text: one line, or two when a long name of several words reads
 * better broken (at the space that makes the longer line shortest).
 * @returns {{ size: number, lines: string[] }}
 */
export function layout(text, width, max, min) {
  const t = String(text);
  const one = fit(t, width, max, min);
  const words = t.split(/\s+/).filter(Boolean);
  if (one.size >= 22 || words.length < 2) return { size: one.size, lines: [one.text] };
  let best = { a: '', b: '', longest: Infinity };
  for (let i = 1; i < words.length; i++) {
    const a = words.slice(0, i).join(' ');
    const b = words.slice(i).join(' ');
    const longest = Math.max(a.length, b.length);
    if (longest < best.longest) best = { a, b, longest };
  }
  // Two lines fit between the label and the bar up to 28 pixels high.
  const size = Math.max(min, Math.min(28, max, Math.floor(width / (best.longest * PER_TEXT))));
  return { size, lines: [fit(best.a, width, size, size).text, fit(best.b, width, size, size).text] };
}

/**
 * The key's picture: 144 × 144 pixels (72 points at 2×), dark, with the label at
 * the top, the big text in the middle and the bar along the bottom. Plain SVG
 * (no filters, no baseline or spacing attributes) so any renderer draws it.
 * @param {Face} f
 * @returns {string}  An SVG document.
 */
export function keySvg(f) {
  // At 72 pixels (a Stream Deck MK.2 key) all this is half the size: the label
  // stays 6.5 pixels high at least, the big text 8.
  const label = fit(f.label.toUpperCase(), 124, 17, 13, PER_CAPS);
  const big = layout(f.text, 124, f.dim ? 24 : 40, 16);
  const ink = f.dim ? '#7d8594' : '#f3f5f8';
  const accent = '#5b8cff';
  const foot = typeof f.bar === 'number'
    ? `<rect x="14" y="116" width="116" height="8" rx="4" fill="#2a2f39"/><rect x="14" y="116" width="${Math.round(116 * Math.max(0, Math.min(100, f.bar)) / 100)}" height="8" rx="4" fill="${f.lit ? accent : '#566070'}"/>`
    : f.lit ? `<circle cx="72" cy="120" r="5" fill="${accent}"/>` : '';
  // The middle of the big text, a little higher when something is under it.
  const mid = foot ? 80 : 86;
  const step = Math.round(big.size * 1.15);
  const lines = big.lines
    .map((line, i) => {
      // A baseline 0.35 of the size below the middle centres the letters on it.
      const y = Math.round(mid + (i - (big.lines.length - 1) / 2) * step + big.size * 0.35);
      return `<text x="72" y="${y}" text-anchor="middle" font-family="${FONT}" font-size="${big.size}" font-weight="600" fill="${ink}">${esc(line)}</text>`;
    })
    .join('');
  return `<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144">`
    + `<rect width="144" height="144" fill="#14161b"/>`
    + `<text x="72" y="34" text-anchor="middle" font-family="${FONT}" font-size="${label.size}" font-weight="600" fill="#8a93a3">${esc(label.text)}</text>`
    + lines
    + foot
    + `</svg>`;
}

/** An SVG document as the data URL `setImage` takes (as in Elgato's guide). */
export const svgUrl = (svg) => `data:image/svg+xml,${encodeURIComponent(svg)}`;

/**
 * What the touch strip of a Stream Deck + shows for a lighting or brightness
 * dial (layout `$B1`: title, value, bar).
 * @param {string} kind
 * @param {any} view  `GET /api/quick`, null while Candela can't be reached.
 */
export function dialFeedback(kind, view) {
  const title = kind === 'lighting' ? 'Lighting' : 'Brightness';
  if (!view) return { title, value: 'Not running', indicator: { value: 0 } };
  const b = pct((Number(view.brightness) || 0) * 100);
  return { title, value: view.lighting ? `${b} %` : 'Off', indicator: { value: b } };
}
