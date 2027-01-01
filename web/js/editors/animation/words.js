// @ts-check
// The animation editor's words for what the service names by id: motions, their
// groups, the presets' groups, the ready-made areas, and an area or a track in short
// words. Ids it doesn't know (a newer service's) show humanised.

import { messages } from '../../lib/i18n.js';
import { humanize } from '../../lib/format.js';
import { chipsOf, isEverything } from '../../lib/areas.js';
import { placeLabel } from '../../lib/key-places.js';

const motionWords = messages('lighting.animation.motions', {
  still: 'Still', gradient: 'Gradient', rainbow: 'Rainbow', wave: 'Wave', chase: 'Comet', scanner: 'Scanner', stripes: 'Stripes',
  wipe: 'Fill', drain: 'Empty', ring: 'Ring', ring_in: 'Ring inwards', breathe: 'Breathe', blink: 'Blink', heartbeat: 'Heartbeat',
  wheel: 'Wheel', snow: 'Snow', water: 'Water', aurora: 'Aurora', confetti: 'Confetti', matrix: 'Rain of code', checker: 'Checks',
  sky: 'Sky', land: 'Landscape', ground: 'Ground', shore: 'Shore', clouds: 'Clouds', flight: 'Flight', grain: 'Grain', noise: 'Static',
  fall: 'Falling', flames: 'Flames', pulse: 'Pulse', flash: 'Flash', recoil: 'Recoil', lightning: 'Lightning', glow: 'Glow', hint: 'Hint',
  alarm: 'Alarm', turns: 'Turns', burst: 'Burst', bar: 'Bar', up: 'Up', down: 'Down', left: 'Left', right: 'Right', rise: 'Rise',
  fill: 'Fill and glitter', finish: 'Finish', edges: 'Edges', throb: 'Throb', border: 'Border', sides: 'Sides', middle: 'Middle',
  claws: 'Claws', cross: 'Cross', slash: 'Slash', splatter: 'Splatter', beam: 'Spot', arc: 'Arc', band: 'Band', sparkle: 'Sparkle',
  heart: 'Heart', aid: 'First aid', spin: 'Spin', faint: 'Faint', dead: 'Dead', fade_to: 'Fade to', span: 'Span', halo: 'Halo', pattern: 'Pattern', shape: 'Shape',
  frame: 'Frame', drift: 'Drift', course: 'Course', cycle: 'Cycle', flag: 'Flag', stars: 'Stars', pillars: 'Pillars', burn: 'Burn',
});

const groupWords = messages('lighting.animation.groups', {
  own: 'Own', all: 'All', hits: 'Hits', alerts: 'Alerts', wins: 'Wins', status: 'Status', racing: 'Racing', nature: 'Nature', motion: 'Motion',
  calm: 'Calm', fill: 'Colour', move: 'Moving', burst: 'Bursts', shape: 'Shapes', other: 'Other', sky: 'Sky', shapes: 'Shapes',
  whole: 'Whole', moving: 'Moving', texture: 'Texture',
});

const areaWords = messages('lighting.animation.areas', {
  everything: 'Everything', keyboard: 'Keyboard', wasd: 'WASD', arrows: 'Arrows', fkeys: 'F keys', numbers: 'Numbers', numpad: 'Number pad',
  letters: 'Letters', space: 'Space row', left: 'Left half', right: 'Right half', mouse: 'Mouse', mousepad: 'Mousepad', headset: 'Headset',
  fans: 'Fans', strips: 'Strips', memory: 'Memory', gpu: 'Graphics card', motherboard: 'Motherboard', drawn: 'Drawn', keys: { one: '{n} key', other: '{n} keys' },
  lights: { one: '{n} light', other: '{n} lights' }, and: '{a} + {b}',
});

/** A motion's name. @param {string} id */
export const motionName = (id) => tryWord(motionWords, id);
/** A group's name (of motions or presets). @param {string} id */
export const groupName = (id) => tryWord(groupWords, id);
/** A ready-made area's name. @param {string} id */
export const readyName = (id) => tryWord(areaWords, id);

/** @param {any} fn @param {string} id */
function tryWord(fn, id) {
  const said = fn(id);
  return said && said !== id ? said : humanize(String(id).replaceAll('_', ' '));
}

/**
 * An area in a few words: "Everything", "WASD + Fans", an own area's name, or
 * "3 keys" for one drawn by hand.
 * @param {any} area @param {{ name: string, area: any[] }[]} [own]
 */
export function areaName(area, own = []) {
  if (isEverything(area)) return areaWords('everything');
  const mine = own.find((o) => JSON.stringify(o.area) === JSON.stringify(area));
  if (mine) return mine.name;
  const { ids, rest } = chipsOf(area);
  const names = ids.map(readyName);
  if (rest.length) {
    const keys = rest.flatMap((p) => (Array.isArray(p.keys) ? p.keys : []));
    if (keys.length && rest.every((p) => Object.keys(p).length === 1 && p.keys)) {
      names.push(keys.length <= 3 ? keys.map(placeLabel).join(' ') : areaWords('keys', { n: keys.length }));
    } else names.push(areaWords('drawn'));
  }
  return names.slice(0, 2).join(' + ') + (names.length > 2 ? ' …' : '');
}
