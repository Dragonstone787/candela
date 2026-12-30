// @ts-check
// The names of the colour roles a theme sets (docs/design/ui-plan.md, 6.1), apart
// from the engine, so the page can put roles on and take them off without
// loading it. css/tokens.css sets each of them for Candela Light and Dark.

/** Every colour role, in the order of the plan's table (section 6.1). */
export const ROLES = [
  'canvas', 'nav', 'surface-1', 'surface-2', 'surface-3', 'popover', 'scrim', 'hover', 'press',
  'text', 'text-2', 'text-3', 'line', 'line-strong', 'focus',
  'accent', 'on-accent', 'accent-text', 'accent-soft', 'accent-line',
  'ok', 'on-ok', 'ok-soft', 'ok-line', 'warn', 'on-warn', 'warn-soft', 'warn-line', 'bad', 'on-bad', 'bad-soft', 'bad-line',
  'series-1', 'series-2', 'series-3', 'series-4', 'series-5', 'series-6', 'series-7', 'series-8', 'grid', 'track',
  'stage', 'stage-grid', 'stage-selection', 'stage-hover', 'tag-1', 'tag-2', 'tag-3', 'tag-4', 'tag-5', 'tag-6',
  'ill-plate', 'ill-body', 'ill-detail', 'ill-stroke', 'ill-screen', 'ill-diffuser',
  'led-off', 'led-rim', 'led-backdrop',
  'tile-temperature', 'tile-load', 'tile-fan', 'tile-power', 'tile-clock', 'tile-game',
];
/** The two shadows a theme sets with the roles. */
export const SHADOWS = ['shadow-pop', 'shadow-drag'];
/** Every custom property a theme sets: `--canvas`, … `--shadow-drag`. */
export const PROPS = [...ROLES, ...SHADOWS].map((r) => `--${r}`);
