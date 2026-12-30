// The page-loading tests' entry, in place of js/main.js: the router and the
// shell's address handling (followAddress, preloadOnIntent), with pages whose
// modules "load" when the test lets them (`t.open.<name>()`).
import { guardUnsaved, PAGES, registerPage, route, tellLogOfErrors } from '../../js/core.js';
import { followAddress, preloadOnIntent } from '../../js/shell.js';

/** What the test reads and does: the loads asked for, in order, and how to finish each. */
const t = {
  /** @type {string[]} */
  asked: [],
  /** @type {Record<string, () => void>} */
  open: {},
  dirty: false,
};
/** @type {any} */ (window).t = t;

/** A page whose module loads once the test opens it. @param {string} name */
function gated(name) {
  registerPage(name, () => {
    t.asked.push(name);
    return new Promise((ok) => {
      t.open[name] = () => {
        PAGES[name] = { title: `Page ${name}`, mount(/** @type {HTMLElement} */ root) { root.textContent = `The ${name} page.`; } };
        ok(undefined);
      };
    });
  });
}
gated('slow');
gated('later');
// A module the server doesn't have, and one that doesn't set its page.
registerPage('broken', () => { t.asked.push('broken'); return import('./no-such-page.js'); });
registerPage('empty', () => { t.asked.push('empty'); return Promise.resolve(); });

// A page that throws while it is built, with something the user might have typed in it.
PAGES.throws = {
  title: 'Throws',
  mount() { throw new Error('the reading is "my own text" here\n    at mount'); },
};
PAGES.home = { title: 'Home', mount(/** @type {HTMLElement} */ root) { root.textContent = 'Home.'; } };
PAGES.editor = {
  title: 'Editor',
  mount(/** @type {HTMLElement} */ root, /** @type {AbortSignal} */ signal) {
    root.textContent = 'An editor.';
    guardUnsaved(() => (t.dirty ? 'the test draft' : null), signal);
  },
};

window.addEventListener('hashchange', (e) => followAddress(e));
preloadOnIntent();
tellLogOfErrors();
route(false);
document.documentElement.dataset.booted = 'true';
