// The entry of the Audio page's tests (audio.test.js, and its Effects windows'
// audio-effects.test.js), in place of js/main.js: the router, the Audio page,
// the Modules page (which lists the Audio effects module, and whose old Effects
// tab leads to the Audio page) and Settings (whose old Sound addresses lead
// there too), the theme's start
// (js/theme/appearance.js) and the shell's frame, without the rest of the
// shell's start. As in main.js, the service's status comes before the first
// route, so the page knows from the start whether it is on the PC Candela runs on.
import { api, emit, route, store } from '../../js/core.js';
import * as look from '../../js/theme/appearance.js';
import '../../js/shell/app.js';
import '../../js/pages/audio.js';
import '../../js/pages/modules.js';
import '../../js/pages/settings.js';

/** @type {any} */ (window).t = { emit, look };
look.startAppearance();
const s = await api.get('/api/status');
store.status = s;
emit('status', s);
window.addEventListener('hashchange', () => route());
route(false);
document.documentElement.dataset.booted = 'true';
