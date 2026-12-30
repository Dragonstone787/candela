// @ts-check
// Settings › Connections: phones and other computers, Home Assistant, programs on
// this PC with the way to the hotkeys and the Stream Deck, and OpenRGB servers.

import { html } from '../../base/lit.js';
import { messages } from '../../lib/i18n.js';
import { boardCard, groupApply } from './board.js';
import { addServerButton, openrgbRows } from './devices.js';
import { bindRow, localApi, localRow, pairing, pairingRows, pairingSheet, tailscaleRow } from './general.js';
import { haApply, haRows, haSensorsSheet, mqtt, sensorChoices } from './home-assistant.js';
import { hotkeys, hotkeysRow, streamDeckRow } from './quick.js';

const t = messages('settings.tab-connections', {
  others: 'Phones and other computers',
  programs: 'Programs',
  pair: 'Pair a phone',
  sensors: 'Shared sensors',
});

/** @type {import('../settings.js').Tab} */
export const tab = {
  uses: [pairing, localApi, mqtt, sensorChoices, hotkeys],
  board: () => html`
    ${boardCard(t('others'), html`${bindRow()}${tailscaleRow()}${pairingRows()}`, { actions: groupApply('bind') })}
    ${boardCard('Home Assistant', haRows(), { actions: haApply() })}
    ${boardCard(t('programs'), html`${localRow()}${hotkeysRow()}${streamDeckRow()}`)}
    ${boardCard('OpenRGB', openrgbRows(), { actions: html`${groupApply('openrgb')}${addServerButton()}` })}`,
  sheets: {
    'pairing-link': { heading: () => t('pair'), body: pairingSheet },
    'mqtt-sensors': { heading: () => t('sensors'), body: haSensorsSheet },
  },
};
