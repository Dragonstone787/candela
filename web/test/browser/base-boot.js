// The base tests' entry, in place of js/main.js: the router, a Lit page whose
// element reads a signal and counts its renders, and an h() page to leave to.
import { PAGES, route } from '../../js/core.js';
import { litPage } from '../../js/base/page.js';
import { CdElement } from '../../js/base/element.js';
import { batch, html, signal } from '../../js/base/lit.js';
import { followSensors, sensors } from '../../js/state.js';

const shown = signal(1);
const other = signal(1);
const t = { shown, other, batch, sensors, followSensors, renders: 0, ended: 0, el: /** @type {any} */ (null) };
/** @type {any} */ (window).t = t;

class TestWatch extends CdElement {
  static properties = { route: { attribute: false } };

  constructor() {
    super();
    /** @type {string[]} */
    this.route = [];
  }

  connectedCallback() {
    super.connectedCallback();
    t.el = this;
    this.life.addEventListener('abort', () => { t.ended++; });
  }

  render() {
    t.renders++;
    return html`<p class="v">${shown.value}</p><p class="r">${this.route.join('/')}</p>`;
  }
}
customElements.define('cd-test-watch', TestWatch);

PAGES.watch = litPage('cd-test-watch', { title: 'Watch', key: () => 'watch' });
PAGES.plain = { title: 'Plain', mount(/** @type {HTMLElement} */ root) { root.textContent = 'A page built with h().'; } };

window.addEventListener('hashchange', () => route());
route(false);
document.documentElement.dataset.booted = 'true';
