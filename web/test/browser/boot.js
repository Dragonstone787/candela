// The browser tests' entry, in place of js/main.js: the router and the pages under
// test, without the shell's start (no status checks, live connection or notices).
import { route } from '../../js/core.js';
import '../../js/pages/kit.js';
import '../../js/pages/sensors.js';

window.addEventListener('hashchange', () => route());
route(false);
document.documentElement.dataset.booted = 'true';
