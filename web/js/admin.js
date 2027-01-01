// Asking for administrator rights, which every "Run with administrator rights"
// button does (pages/performance.js, Devices, Games, Settings), and the word when
// Candela came back from it without them. Its words are the buttons' too.

import { api, LONG_TIMEOUT, on, storage, store, toast } from './core.js';
import { messages } from './lib/i18n.js';
import { adminRestart } from './lib/admin-restart.js';

export const t = messages('shell.admin', {
  run: 'Run with administrator rights',
  waiting: 'Waiting for Windows…',
  restarts: 'Candela restarts with administrator rights; this page reconnects by itself',
  failed: 'Couldn\'t restart with administrator rights: {why}',
  notAdmin: 'This Windows account isn’t an administrator, so Candela can’t get administrator rights for it. Sign in with an administrator account for that.',
  without: 'Candela started again without administrator rights: Windows didn’t start it through its login task. Settings › General shows what is wrong with that task.',
});

/** Which run asked for the restart, and when (lib/admin-restart.js). */
const ASKED = 'adminAsked';

/** Whether "Run with administrator rights" can work for this Windows account. */
export const canElevate = () => store.status?.can_elevate !== false;

/** The account isn't an administrator: what the pages say instead of the button. */
export const notAdminText = () => t('notAdmin');

/** `POST /api/admin`, remembering that this run asked, to tell how it came back. */
export async function askForAdmin() {
  const run = String(store.status?.instance ?? '');
  const r = await api.post('/api/admin', {}, { timeout: LONG_TIMEOUT });
  storage.set(ASKED, { run, at: Date.now() });
  return r;
}

/** Says so when the restart asked for came back without administrator rights. Call once. */
export function watchAdminRestart() {
  on('status', (s) => {
    const asked = storage.get(ASKED);
    if (!asked) return;
    const came = adminRestart(asked, s, Date.now());
    if (came === 'waiting') return;
    storage.remove(ASKED);
    if (came === 'without') toast(t('without'), { kind: 'warn', timeout: 20000 });
  });
}

