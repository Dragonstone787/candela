// Candela for Stream Deck: keys and dials for Candela's lighting, brightness,
// profiles and cooling profiles, and keys that show a sensor's value. Stream
// Deck starts this program; it talks to Candela's service on this PC.

import streamDeck from '@elgato/streamdeck';
import { ACTION_IDS, CandelaAction } from './actions.js';
import { Candela, isLoopback, parseAddress } from './candela.js';
import { Hub } from './hub.js';

/** The plugin's own settings (for every key): Candela's address, if set. */
const globals = { address: '' };

const candela = new Candela({ address: () => globals.address });
const hub = new Hub(candela, { log: (msg) => streamDeck.logger.warn(msg) });

/** Takes an address set in a property inspector (empty: find Candela by itself). */
function useAddress(text) {
  globals.address = String(text ?? '').trim();
  candela.forget();
  hub.refresh();
}

/**
 * Answers a property inspector: `{ask: "choices"}` asks for the profiles, cooling
 * profiles and values to choose from; `{address}` sets Candela's address.
 */
async function answer(ev) {
  const msg = ev.payload && typeof ev.payload === 'object' ? ev.payload : {};
  let error = '';
  if (typeof msg.address === 'string') {
    const text = msg.address.trim();
    const target = parseAddress(text);
    if (text && (!target || !isLoopback(target.host))) {
      error = 'Type an address on this PC, such as 127.0.0.1:7733.';
    } else {
      await streamDeck.settings.setGlobalSettings({ address: text });
      useAddress(text);
    }
  } else if (msg.ask !== 'choices') {
    return;
  }
  const choices = await hub.choices(candela);
  await streamDeck.ui.sendToPropertyInspector({
    choices: { ...choices, address: globals.address, how: candela.target?.how ?? null, error },
  });
}

for (const id of ACTION_IDS) streamDeck.actions.registerAction(new CandelaAction(id, hub, answer));

await streamDeck.connect();

const saved = await streamDeck.settings.getGlobalSettings();
if (typeof saved?.address === 'string' && saved.address.trim()) useAddress(saved.address);
