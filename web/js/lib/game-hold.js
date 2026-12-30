// @ts-check
// What Settings › This PC says under "Hold graphics card and RAM lighting during
// games": which devices it is for, and whether it holds them now. Pure (no DOM),
// so it is tested on its own.

import { listText } from './format.js';
import { messages } from './i18n.js';

const tr = messages('settings.game-hold', {
  off: { one: 'Off: {list} keeps moving during games.', other: 'Off: {list} keep moving during games.' },
  holding: 'Holding {list} still now: {reason}.',
  aGameRuns: 'a game runs',
  gameRuns: '{game} is running',
  notNow: 'For {list}. Not held now.',
  nothingToHold: 'No graphics card or RAM lighting on the SMBus is connected, so there is nothing to hold.',
});

/**
 * The status's `game_hold`.
 * @typedef {{ devices?: string[], holding?: boolean, reason?: string | null }} GameHold
 */

/** Why it holds, from the service's "War Thunder is running". @param {string | null | undefined} reason */
function reasonText(reason) {
  if (!reason) return tr('aGameRuns');
  const game = /^(.+) is running$/.exec(reason);
  return game ? tr('gameRuns', { game: game[1] }) : reason;
}

/**
 * The line under the setting, or null when the service doesn't say (an older one).
 * @param {GameHold | null | undefined} hold
 * @param {{ id: string, name?: string }[]} devices  the device list, for names
 * @param {boolean} on  the setting is on
 * @returns {string | null}
 */
export function holdText(hold, devices, on) {
  if (!hold || !Array.isArray(hold.devices)) return null;
  if (!hold.devices.length) return tr('nothingToHold');
  const names = hold.devices.map((id) => devices.find((d) => d.id === id)?.name || id);
  const list = listText(names);
  if (!on) return tr('off', { n: names.length, list });
  if (hold.holding) return tr('holding', { list, reason: reasonText(hold.reason) });
  return tr('notNow', { list });
}
