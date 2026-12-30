// What the Performance page (gpu.js) shares with others: the
// "Run with administrator rights" button (also on the On-screen display and
// Device capture pages).

import { api, btn, busy, fill, LONG_TIMEOUT, store, toast } from '../core.js';
import { note } from '../ui.js';
import { messages } from '../lib/i18n.js';

const t = messages('shell.admin', {
  run: 'Run with administrator rights',
  waiting: 'Waiting for Windows…',
  restarts: 'Candela restarts with administrator rights; this page reconnects by itself',
  failed: 'Couldn\'t restart with administrator rights: {why}',
});

/**
 * "Run with administrator rights": Candela sets itself up to start with them and
 * restarts (Windows asks first). Only on Windows; elsewhere null. When Candela
 * refuses (its folder can be changed without the rights, say), the reason shows
 * in `msg` as the service words it, since it says the way out.
 * @param {HTMLElement} [msg]  Where a refusal shows; a toast without it.
 */
export function adminButton(msg) {
  if (store.status?.platform !== 'windows') return null;
  const b = btn(t('run'), () => busy(b, async () => {
    if (msg) fill(msg);
    try {
      await api.post('/api/admin', {}, { timeout: LONG_TIMEOUT });
      toast(t('restarts'), { kind: 'ok', timeout: 6000 });
    } catch (e) {
      if (msg) fill(msg, note(e.message, 'bad'));
      else toast(t('failed', { why: e.message }), { kind: 'error' });
    }
  }, t('waiting')), { sm: true, primary: true });
  return b;
}
