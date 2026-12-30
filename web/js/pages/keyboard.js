// @ts-check
// Keybinds (`#/keyboard`): what the keys and buttons of the user's devices do, in tabs
// (links in the page header, as Cooling's are):
//
// - Hotkeys (`#/keyboard`; pages/keyboard/hotkeys.js): keys that do something in Candela
//   or press another key, from any program, on a drawing of the user's own keyboard, of
//   the mouse, and of any stick, gamepad or Stream Deck.
// - Keys (`#/keyboard/keys`; pages/keyboard/stored.js): what the keys of a keyboard do
//   that keeps that itself (Keychron's), changed in the keyboard.
// - Layouts (`#/keyboard/layouts`; pages/keyboard/layouts.js): Windows layouts of the
//   user's own, ready-made ones and an editor, with the Keyboard layouts module.
// - Games (`#/keyboard/games/<id>`; pages/keyboard/games.js): what each key does in a
//   game, read from the game's own file; it only shows.

import { PAGES } from '../core.js';
import { CdElement } from '../base/element.js';
import { litPage } from '../base/page.js';
import { html } from '../base/lit.js';
import '../kit/layout.js';
import '../kit/tabs.js';
import { messages } from '../lib/i18n.js';
import './keyboard/games.js';
import './keyboard/hotkeys.js';
import './keyboard/layouts.js';
import './keyboard/stored.js';

const t = messages('keyboard', {
  title: 'Keybinds',
  hotkeys: 'Hotkeys',
  keys: 'Keys',
  layouts: 'Layouts',
  games: 'Games',
});

const TABS = [
  { value: '', label: t('hotkeys'), href: '#/keyboard' },
  { value: 'keys', label: t('keys'), href: '#/keyboard/keys' },
  { value: 'layouts', label: t('layouts'), href: '#/keyboard/layouts' },
  { value: 'games', label: t('games'), href: '#/keyboard/games' },
];

class CdKeyboardPage extends CdElement {
  static properties = { route: { attribute: false } };

  constructor() {
    super();
    /** @type {string[]} */
    this.route = [];
  }

  render() {
    const tab = TABS.find((x) => x.value && x.value === this.route[0])?.value ?? '';
    return html`<cd-page heading=${t('title')} .nav=${html`<cd-tabs label=${t('title')} .items=${TABS} value=${tab}></cd-tabs>`}>
      ${tab === 'layouts' ? html`<cd-keyboard-layouts></cd-keyboard-layouts>` : tab === 'keys' ? html`<cd-keyboard-stored></cd-keyboard-stored>`
        : tab === 'games' ? html`<cd-keyboard-games .game=${this.route[1] ?? ''}></cd-keyboard-games>` : html`<cd-keyboard-hotkeys></cd-keyboard-hotkeys>`}
    </cd-page>`;
  }
}
customElements.define('cd-keyboard-page', CdKeyboardPage);

PAGES.keyboard = litPage('cd-keyboard-page', { title: t('title'), key: () => 'keyboard' });
