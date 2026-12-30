// @ts-check
// What the Devices page says of hardware that is plugged in and has a driver, but
// couldn't be opened: it has no place in the list, so without this it would just be
// missing. `GET /api/devices/unopened` (docs/develop/api/device-connection.md).

import { CdElement, icon } from '../../base/element.js';
import { html, nothing } from '../../base/lit.js';
import { api, on } from '../../core.js';
import '../../kit/button.js';
import '../../kit/list.js';
import { messages } from '../../lib/i18n.js';
import { onThisPc } from '../../shell.js';

const t = messages('devices.unopened', {
  heading: 'Not opened',
  busy: 'Another program is using it. Candela tries again every 15 seconds.',
  tryAgain: 'Try again',
  trying: 'Trying…',
});

/** @typedef {{ name: string, why: string, busy: boolean }} Unopened */

/** `scanning`: a search runs. Its button sends `again`, for the page to search. */
class CdUnopenedDevices extends CdElement {
  static boxless = true;

  static properties = {
    scanning: { type: Boolean },
    found: { state: true },
  };

  constructor() {
    super();
    this.scanning = false;
    /** @type {Unopened[]} */
    this.found = [];
  }

  connectedCallback() {
    super.connectedCallback();
    this.#load();
    // The page asks for its devices every few seconds, and after each search.
    on('devices', () => this.#load(), this.life);
  }

  async #load() {
    const life = this.life;
    // An older service doesn't tell.
    const found = await api.get('/api/devices/unopened').catch(() => []);
    if (!life.aborted) this.found = Array.isArray(found) ? found : [];
  }

  render() {
    if (!this.found.length) return nothing;
    return html`<section class="dv-group-sec dv-unopened" aria-labelledby="dv-g-unopened">
      <div class="dv-unopened-head">
        <h2 class="dv-group-title" id="dv-g-unopened">${icon('warn')}${t('heading')}<span class="dv-group-count">${this.found.length}</span></h2>
        ${onThisPc() ? html`<cd-button small icon="refresh" label=${t('tryAgain')} ?busy=${this.scanning} busy-label=${t('trying')}
          @click=${() => this.dispatchEvent(new CustomEvent('again', { bubbles: true }))}></cd-button>` : nothing}
      </div>
      <cd-list class="dv-rows" label=${t('heading')}>${this.found.map((d) => html`<cd-item heading=${d.name} description=${d.busy ? t('busy') : d.why}></cd-item>`)}</cd-list>
    </section>`;
  }
}
customElements.define('cd-unopened-devices', CdUnopenedDevices);
