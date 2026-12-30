// @ts-check
// Monitor's graphics cards (`#/monitor/cards`, from the page's Panels menu), with
// two or more of them: each card's name and place in the order, and whether the
// overview shows them separately or as one. Saved at once (`PUT /api/sensors/cards`).
// They were a card of Settings › Sensors; `#/monitor/cards/<row>` marks a row.

import { CdElement } from '../base/element.js';
import { computed, html, repeat } from '../base/lit.js';
import { api } from '../lib/api.js';
import { messages } from '../lib/i18n.js';
import { cardWhere, graphicsCards } from '../lib/sensor-parts.js';
import { followSensors, sensors } from '../state.js';
import '../kit/button.js';
import '../kit/input.js';
import '../kit/segmented.js';
import { row } from './settings/board.js';
import { here, save } from './settings/store.js';

const t = messages('monitor.cards', {
  loading: 'Loading…',
  one: 'With two or more graphics cards, their names and order are set here.',
  cardName: 'Name of the card in {where}',
  up: 'Move {name} up',
  down: 'Move {name} down',
  show: 'On Monitor',
  separately: 'Separately',
  asOne: 'As one',
  help: 'A name stays with its slot while a card of the same model is in it; empty, Candela names it. The first card comes first on Monitor, Home and Performance.',
  nameSaved: 'Name saved',
  orderSaved: 'Order saved',
  showSaved: 'Saved',
});

/** The graphics cards with an address, in their order. */
const list = computed(() => graphicsCards(sensors.value?.parts ?? []));
/** Whether there is anything to set: two or more. */
export const severalCards = computed(() => list.value.length > 1);

class CdSensorCards extends CdElement {
  static properties = { mark: {} };

  constructor() {
    super();
    /** The row to mark, from the address. */
    this.mark = '';
    /** @type {{ now: () => void } | null} */
    this.poller = null;
  }

  connectedCallback() {
    super.connectedCallback();
    this.poller = followSensors(this.life);
  }

  updated() {
    if (!this.mark || !severalCards.peek()) return;
    const el = /** @type {(HTMLElement & { highlight?: () => void }) | null} */ (this.querySelector(`#setting-${CSS.escape(this.mark)}`));
    this.mark = '';
    requestAnimationFrame(() => el?.highlight?.());
  }

  /** @param {string} id @param {object} body @param {string} done */
  async #put(id, body, done) {
    await save(id, () => api.put('/api/sensors/cards', body), { done });
    this.poller?.now();
  }

  /** @param {number} i @param {number} by */
  #move(i, by) {
    const order = list.peek().map((p) => p.key);
    const [k] = order.splice(i, 1);
    order.splice(i + by, 0, k);
    return this.#put(`gpu-card-${i}`, { order }, t('orderSaved'));
  }

  render() {
    const cards = list.value;
    if (!sensors.value) return html`<p class="settings-muted" role="status">${t('loading')}</p>`;
    if (cards.length < 2) return html`<p class="settings-muted">${t('one')}</p>`;
    const off = !here();
    const asOne = sensors.value.cards.as_one;
    return html`<div class="st-rows">${repeat(cards, (p) => p.key, (p, i) => {
      const where = cardWhere(p);
      return row({
        id: `gpu-card-${i}`, heading: where,
        content: html`<cd-input class="grow" label=${t('cardName', { where })} hide-label nullable
            .value=${p.auto_name ? p.name : null} placeholder=${p.auto_name || p.name} maxlength="64" ?disabled=${off}
            @change=${(/** @type {Event} */ e) => {
              const v = /** @type {any} */ (e.currentTarget).value;
              this.#put(`gpu-card-${i}`, { card: p.key, name: typeof v === 'string' && v.trim() ? v.trim() : null }, t('nameSaved'));
            }}></cd-input>
          <cd-button small ghost icon-only icon="up" label=${t('up', { name: p.name })} ?disabled=${off || i === 0} @click=${() => this.#move(i, -1)}></cd-button>
          <cd-button small ghost icon-only icon="down" label=${t('down', { name: p.name })} ?disabled=${off || i === cards.length - 1} @click=${() => this.#move(i, 1)}></cd-button>`,
      });
    })}
    ${row({
      id: 'graphics-cards', heading: t('show'), help: t('help'),
      content: html`<cd-segmented label=${t('show')} hide-label small .options=${[{ value: 'apart', label: t('separately') }, { value: 'one', label: t('asOne') }]}
        .value=${asOne ? 'one' : 'apart'} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => this.#put('graphics-cards', { as_one: /** @type {any} */ (e.currentTarget).value === 'one' }, t('showSaved'))}></cd-segmented>`,
    })}</div>`;
  }
}
customElements.define('cd-sensor-cards', CdSensorCards);
