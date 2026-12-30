// @ts-check
// A hotkey on a key that a keyboard keeps itself (Keys › "Use as a hotkey") is gone, off
// or on another key: the keyboard still sends the spare key, F13 to F24, which nothing
// uses, so that key does nothing now, on every computer. This says so once the keyboard
// has answered, outside any dialog, and offers to put the key back as Keys does
// (crates/candela-daemon/src/keyboards/stored.rs).

import { LONG_TIMEOUT, api, reportError, toast } from '../../core.js';
import { bareKey, deviceOf, isMouse, sameHotkey } from '../../lib/hotkey.js';
import { messages } from '../../lib/i18n.js';
import { SPARE, numberAt, spareAt, spotName } from '../../lib/stored.js';
import { enc } from '../../lib/util.js';
import { askFirst } from './stored-dialog.js';

const t = messages('keyboard.spare', {
  dead: '{name} on {keyboard} does nothing now.',
  back: 'Put back',
  done: '{name} does what it did before.',
});

/** Whether a hotkey's key may be one a keyboard sends for it: F13 to F24. @param {string} key */
export const maySpare = (key) => !!key && !deviceOf(key) && !isMouse(key) && SPARE.includes(bareKey(key));

/**
 * Looks whether a keyboard that keeps its keys sends `key` on a key Candela changed, and
 * says that this key does nothing now. Not while `kept` has a hotkey that is on with it.
 * @param {string} key @param {{ key: string, on: boolean }[]} [kept]
 */
export async function spareLeft(key, kept = []) {
  if (!maySpare(key) || kept.some((h) => h.on && sameHotkey(h.key, key))) return;
  const found = await api.get('/api/keyboards').catch(() => null);
  const keyboards = (found?.keyboards ?? []).filter((/** @type {any} */ k) => k.keeps_keys && k.connected !== false);
  for (const keyboard of keyboards) {
    const path = `/api/keyboards/${enc(keyboard.id)}/keys`;
    /** @type {import('../../lib/stored.js').Stored | null} */
    const view = await api.get(path, { timeout: LONG_TIMEOUT }).catch(() => null);
    const left = view?.changed.filter((c) => sameHotkey(spareAt(view, c.at), key)) ?? [];
    if (!view || !left.length) continue;
    const name = spotName(view, left[0].at, found.keys ?? {});
    const changes = left.map((c) => ({ at: c.at, was: numberAt(view, c.at), to: c.first }));
    const back = async () => {
      try {
        const stored = await askFirst(view, async (sure) => {
          const after = await api.patch(path, { changes, sure }, { timeout: LONG_TIMEOUT });
          if (after?.result?.error) throw new Error(after.result.error.text);
        });
        if (stored) toast(t('done', { name }), { kind: 'ok' });
      } catch (e) {
        reportError(e);
      }
    };
    toast(t('dead', { name, keyboard: keyboard.name }), { kind: 'warn', action: { label: t('back'), run: back } });
    return;
  }
}
