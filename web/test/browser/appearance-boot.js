// The Appearance tests' entry, in place of js/main.js: the router, the settings
// page and the theme's start (js/theme/appearance.js), and the shell's frame
// (the side nav, the page header), without the rest of the shell's start. The service's status comes once, as the shell's first status
// check would bring it; `window.t.emit` sends what the live connection would, and
// `window.t.look` is js/theme/appearance.js, for waits that can't await.
import { api, emit, route, store } from '../../js/core.js';
import * as look from '../../js/theme/appearance.js';
import '../../js/shell/app.js';
import '../../js/pages/settings.js';
import '../../js/pages/kit.js';

/** @type {any} */ (window).t = { emit, look };
look.startAppearance();
window.addEventListener('hashchange', () => route());
route(false);
const s = await api.get('/api/status');
store.status = s;
emit('status', s);
document.documentElement.dataset.booted = 'true';
