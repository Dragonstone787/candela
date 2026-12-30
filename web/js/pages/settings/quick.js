// @ts-check
// Settings › Connections › Programs: the way to the hotkeys (the Keybinds page has
// them), and what the Stream Deck plugin does (nothing to set).

import { api } from '../../lib/api.js';
import { opener, row, val } from './board.js';
import { Source } from './source.js';
import { messages } from '../../lib/i18n.js';

const t = messages('settings.quick', {
  hotkeys: 'Hotkeys',
  hotkeysHelp: 'Keys that switch a profile, the lighting, your microphone and more, in every program. They are on the page Keybinds.',
  hotkeyCount: { none: 'None set', one: '1 set', other: '{n} set' },
  open: 'Open Keybinds',
  deck: 'Stream Deck',
  plugin: 'Its own plugin, in integrations/streamdeck',
  deckKeys: 'Its keys: {list}',
  setupText: 'Install Candela’s plugin in the Stream Deck app, then drag its keys onto your Stream Deck. It finds Candela on this PC by itself; nothing to set here.',
  setupHelp: 'The plugin is in Candela’s source, in integrations/streamdeck; its README says how to build and install it. It talks to Candela on this PC only.',
  deckLighting: 'Lighting',
  deckLightingText: ' on and off, and the brightness: a key, or a dial on a Stream Deck +.',
  deckProfile: 'Profile',
  deckProfileText: ': the next, the one before, or a chosen one; the key shows which runs.',
  deckCooling: 'Cooling profile',
  deckCoolingText: ': Quiet, Balanced, Performance, or the next one.',
  deckValue: 'Value',
  deckValueText: ': a temperature or another sensor on the key, such as the CPU’s or the coolant’s.',
});

/** What the Stream Deck's keys do. */
const DECK_KEYS = [
  [t('deckLighting'), t('deckLightingText')],
  [t('deckProfile'), t('deckProfileText')],
  [t('deckCooling'), t('deckCoolingText')],
  [t('deckValue'), t('deckValueText')],
];

/** The hotkeys (`GET /api/hotkeys`). */
export const hotkeys = new Source(() => api.get('/api/hotkeys'));

/** How many hotkeys there are, and the way to them. */
export function hotkeysRow() {
  const list = hotkeys.value?.hotkeys;
  return row({
    id: 'hotkeys', heading: t('hotkeys'), anywhere: true, help: t('hotkeysHelp'),
    content: opener('#/keyboard', t('hotkeys'), Array.isArray(list) ? t('hotkeyCount', { n: list.length }) : t('open')),
  });
}

/** What the Stream Deck plugin is and does: nothing to set. */
export const streamDeckRow = () => row({
  id: 'stream-deck', heading: t('deck'), anywhere: true,
  help: `${t('setupText')} ${t('setupHelp')} ${t('deckKeys', { list: DECK_KEYS.map(([what, text]) => `${what}${text}`).join(' ') })}`,
  content: val(t('plugin'), { dim: true }),
});
