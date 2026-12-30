// The Settings tests' entry, in place of js/main.js: the router, the Settings
// page and the theme's start (js/theme/appearance.js), and the shell's frame
// (the side nav, the page header), without the rest of the shell's start. As in main.js, the service's status comes before the first
// route, so a page knows from the start whether it is on the PC Candela runs on;
// `window.t.emit` sends what the live connection would.
import { api, emit, route, store } from '../../js/core.js';
import * as look from '../../js/theme/appearance.js';
import '../../js/shell/app.js';
import '../../js/pages/settings.js';

/** @type {any} */ (window).t = { emit, look };
look.startAppearance();
const s = await api.get('/api/status');
store.status = s;
emit('status', s);
window.addEventListener('hashchange', () => route());
route(false);
document.documentElement.dataset.booted = 'true';
