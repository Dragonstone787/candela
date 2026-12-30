// @ts-check
// Keybinds › Hotkeys (`#/keyboard`): keys and buttons that do something in Candela from any
// program, or press another key. The user's keyboard is drawn with what its keys do, and
// the mouse beside it (below it where the keyboard would have to get smaller). Any stick,
// gamepad or Stream Deck plugged in can be chosen instead; what is pressed on it lights up
// in its drawing. A click on a key or a button gives it something to do
// (hotkey-dialog.js). Under them the list of all, each
// hotkey with how it is doing and what it did last, and what shows on the screen when one
// is pressed. The service registers the keys with Windows and looks at the mouse's buttons
// (crates/candela-daemon/src/hotkeys.rs; docs/develop/api/quick-control.md, "Hotkeys"). Elsewhere the tab lists
// the commands that do the same, for the desktop's own shortcuts.

import { api, reportError, toast } from '../../core.js';
import { CdElement } from '../../base/element.js';
import { html, nothing, repeat } from '../../base/lit.js';
import '../../kit/button.js';
import '../../kit/card.js';
import '../../kit/display.js';
import '../../kit/hotkey.js';
import '../../kit/keymap.js';
import '../../kit/layout.js';
import '../../kit/list.js';
import '../../kit/menu.js';
import { MOUSE_PICKABLE } from '../../kit/mousemap.js';
import '../../kit/segmented.js';
import '../../kit/switch.js';
import { actionIcon, actionText, choiceAction, commandOf, groupName, offeredName } from '../../lib/actions.js';
import { buttonBoard, heldOn } from '../../lib/buttons.js';
import { fmtClock } from '../../lib/format.js';
import { bareKey, deviceOf, hotkeyService, hotkeyText, isMouse, keyWord } from '../../lib/hotkey.js';
import { formatList, language, messages } from '../../lib/i18n.js';
import { enc } from '../../lib/util.js';
import { onThisPc } from '../../shell.js';
import { copyText, poll } from '../../ui.js';
import { boardPicker, chosenDevice, chosenMouse, devicePicker, drawnBoard, mousePicker, onDevices } from './board-pick.js';
import { editHotkey, typesText } from './hotkey-dialog.js';
import { maySpare, spareLeft } from './spare-left.js';

/** @typedef {import('./hotkey-dialog.js').Hotkeys} Hotkeys @typedef {import('./hotkey-dialog.js').Hotkey} Hotkey */
/** @typedef {import('../../lib/actions.js').Offered} Offered @typedef {import('./board-pick.js').Boards} Boards */
/** @typedef {import('../../lib/board.js').BoardKey} BoardKey @typedef {import('../../lib/buttons.js').Controller} Controller */

const t = messages('keyboard.hotkeys', {
  loading: 'Loading…',
  couldnt: 'Couldn’t read the hotkeys.',
  older: 'Hotkeys need a newer version of the Candela service.',
  otherPc: 'Hotkeys can be made and changed on the PC Candela runs on.',
  // The drawn keyboard.
  yours: 'Your keyboard',
  yoursText: 'Click a key to give it something to do. The marked ones have a hotkey.',
  yoursKeys: 'Your {name} can also use a key alone, without Ctrl or Alt: under Keys.',
  yoursLook: 'The marked keys have a hotkey.',
  newWith: 'New hotkey with {key}',
  turnRight: 'New hotkey when it’s turned right',
  turnLeft: 'New hotkey when it’s turned left',
  pushed: 'New hotkey when it’s pressed',
  knobVolume: 'Use it for the volume',
  knobVolumeText: 'Turn it to set the volume, press it to mute.',
  // The drawn mouse.
  mouse: 'Mouse',
  mouseText: 'Click the wheel or a side button to give it something to do. The program in front gets the click too.',
  mouseLook: 'The marked buttons have a hotkey.',
  mouseSettingsOf: 'Settings of {name}',
  // Another device with buttons.
  buttons: 'Buttons',
  deviceText: 'Click a button to give it something to do. To find one, press it on the device: it lights up here. Games go on seeing it.',
  deviceDeckText: 'Click a key to give it something to do. To find one, press it on the device: it lights up here.',
  // A Stream Deck Candela shows nothing on, whose keys the Stream Deck app gives something to do.
  deck: 'Stream Deck',
  deckText: 'Its keys are set in the Stream Deck app, with Candela’s plugin, or here once Candela shows something on it',
  // The list.
  hotkeys: 'Hotkeys',
  hotkeysText: 'They work in other programs and games too, whether or not Candela’s window is open. A game can switch all hotkeys off while you play.',
  add: 'New hotkey',
  none: 'No hotkeys yet',
  noneText: 'Click a key on the keyboard above, or start with one of these:',
  more: 'More for {key}',
  edit: 'Change',
  remove: 'Remove',
  removed: '{key} is an ordinary key again.',
  // F13 to F24, which a keyboard may still send for it.
  removedSpare: 'The hotkey on {key} is removed.',
  // Hold to talk keeps the microphone muted, and the device with its key is gone.
  talkMuted: 'The microphone is muted; its key isn’t connected.',
  talkOn: 'Turn the microphone on',
  removedButton: '{key} is an ordinary button again.',
  undo: 'Undo',
  onOff: '{name} is on',
  // How one is doing.
  off: 'Off',
  gone: 'What it is for isn’t there any more',
  sameKey: 'Another hotkey has the same key',
  unreadable: 'The settings file has a key Candela can’t read',
  taken: 'Another program has this key. Candela tries again every minute',
  starting: 'One moment…',
  noKeyboard: 'Works while Candela lights the keyboard that has this key. None does now',
  noDevice: 'The device isn’t plugged in, or Candela can’t read its buttons',
  noLonger: 'AltGr no longer types {signs}',
  noLongerIn: 'AltGr no longer types {signs} on your {language} keyboard',
  lastAt: '{time}: {text}',
  // What shows on the screen.
  onScreen: 'On the screen',
  note: 'Say what a hotkey did',
  noteText: 'For a moment, where the on-screen display shows notifications, also while the display is off.',
  // Without Windows' hotkeys.
  commands: 'Commands for your desktop’s shortcuts',
  commandsText: 'On this system your desktop has the hotkeys. Make a shortcut in its keyboard settings that runs one of these commands.',
  copy: 'Copy',
  copyNamed: 'Copy “{command}”',
  copied: 'Copied',
  copyFailed: 'The browser didn’t let Candela copy it.',
});

/** What someone starts with. @type {import('../../lib/actions.js').Action[]} */
const STARTERS = [{ action: 'lighting_toggle' }, { action: 'profile_next' }, { action: 'microphone_toggle' }, { action: 'cooling_cycle' }];
/** What a knob does to Windows, turned and pressed. */
const KNOB = /** @type {const} */ ([['VolumeUp', 'turnRight'], ['VolumeDown', 'turnLeft'], ['VolumeMute', 'pushed']]);
/** The same, for one that does nothing by itself while Candela lights its keyboard. */
const KNOB_ACTIONS = ['volume_up', 'volume_down', 'volume_mute'];

/**
 * The key a knob is to a hotkey, turned either way and pressed: one its keyboard tells of,
 * else what Windows sees; none for any other key.
 * @param {BoardKey} key @returns {[string, 'turnRight' | 'turnLeft' | 'pushed'][]}
 */
function knobKeys({ round, code, own, turns }) {
  if (turns) return [[turns[1], 'turnRight'], [turns[0], 'turnLeft'], [own ?? '', 'pushed']];
  return round && !code && !own ? KNOB.map(([name, how]) => [name, how]) : [];
}
/** How often the list is asked for: long enough to read what a hotkey just did. */
const POLL_MS = 2000;
/** How often it is looked which devices there are. */
const DEVICES_MS = 5000;
/** How long the service waits for a button to be pressed before it is asked again. */
const PRESSED_S = 20;
/** A button shows as held for at least this long, so that a tap can be seen. */
const TAP_MS = 200;
/** As many buttons of a stick side by side; fewer on a phone. */
const SIDE_BY_SIDE = 16;

class CdKeyboardHotkeys extends CdElement {
  static boxless = true;

  static properties = {
    view: { state: true },
    offered: { state: true },
    boards: { state: true },
    error: { state: true },
    working: { state: true },
    down: { state: true },
  };

  /** Ends the look at what is pressed; of which device. @type {{ id: string, stop: AbortController } | null} */
  #looking = null;

  constructor() {
    super();
    /** @type {Hotkeys | null} */
    this.view = null;
    /** What there is to do. @type {Offered[]} */
    this.offered = [];
    /** @type {Boards | null} */
    this.boards = null;
    /** @type {any} */
    this.error = null;
    /** The hotkey being changed here. */
    this.working = '';
    /** The keys of the drawn device that are held. @type {string[]} */
    this.down = [];
  }

  connectedCallback() {
    super.connectedCallback();
    const life = this.life;
    this.#loadRest();
    // A profile may be new, another keyboard connected or its layout changed meanwhile.
    window.addEventListener('focus', () => this.#loadRest(), { signal: life });
    onDevices(() => this.#loadRest(), life);
    // What a hotkey did just now, and whether a key another program had is free.
    poll(async () => { if (!this.working) await this.#load(); }, POLL_MS, life);
    // A stick may be plugged in or pulled out.
    poll(() => this.#loadRest(), DEVICES_MS, life);
    // Hidden, the page looks at nothing.
    document.addEventListener('visibilitychange', () => this.requestUpdate(), { signal: life });
  }

  disconnectedCallback() {
    this.#look(null);
    super.disconnectedCallback();
  }

  updated() {
    const boards = this.view?.supported && onThisPc() && document.visibilityState === 'visible' ? this.boards : null;
    this.#look(boards ? chosenDevice(boards) : null);
  }

  /** Shows what is pressed on a device, from now on; null: on none. @param {Controller | null} device */
  #look(device) {
    if ((this.#looking?.id ?? '') === (device?.id ?? '')) return;
    this.#looking?.stop.abort();
    this.#looking = null;
    if (this.down.length) this.down = [];
    if (!device) return;
    const stop = new AbortController();
    this.#looking = { id: device.id, stop };
    this.#showPressed(device.id, stop.signal);
  }

  /** @param {string} id  The device's. @param {AbortSignal} signal */
  async #showPressed(id, signal) {
    /** @type {number | undefined} */
    let after;
    let tap = 0;
    while (!signal.aborted) {
      const told = await hotkeyService.pressed(PRESSED_S, after, signal).catch(() => null);
      if (signal.aborted) return;
      if (!told || typeof told.count !== 'number') {
        // An older service, or one that is away: asked again after a while.
        await new Promise((resolve) => { setTimeout(resolve, DEVICES_MS); });
        continue;
      }
      const held = heldOn(told.down ?? [], id);
      const last = after != null && told.count !== after && told.last ? heldOn([told.last], id) : [];
      after = told.count;
      clearTimeout(tap);
      this.down = [...new Set([...held, ...last])];
      if (last.some((k) => !held.includes(k))) tap = window.setTimeout(() => { if (!signal.aborted) this.down = held; }, TAP_MS);
    }
  }

  async #load() {
    const life = this.life;
    try {
      const view = await api.get(`/api/hotkeys?language=${enc(language())}`);
      if (life.aborted || this.working) return;
      this.error = null;
      this.view = view;
    } catch (e) {
      if (!life.aborted && !this.view) this.error = e;
    }
  }

  async #loadRest() {
    const life = this.life;
    const [actions, boards] = await Promise.all(['/api/quick/actions', '/api/keyboards'].map((path) => api.get(path).catch(() => null)));
    if (life.aborted) return;
    if (Array.isArray(actions?.actions)) this.offered = actions.actions;
    if (Array.isArray(boards?.keyboards)) this.boards = boards;
  }

  /**
   * Sends a change and shows what came of it.
   * @param {string} id  The hotkey it is about. @param {() => Promise<Hotkeys>} change
   */
  async #change(id, change) {
    this.working = id || 'new';
    try {
      this.view = await change();
      return true;
    } catch (e) {
      reportError(e);
      return false;
    } finally {
      this.working = '';
    }
  }

  /** @param {Hotkey | null} hotkey @param {import('./hotkey-dialog.js').Start} [start] */
  #edit(hotkey, start) {
    if (this.view) editHotkey({ view: this.view, offered: this.offered, hotkey, start, onView: (view) => { this.view = view; } });
  }

  /** @param {Hotkey} h @param {boolean} on */
  #turn(h, on) {
    this.#change(h.id, () => api.patch(`/api/hotkeys/${enc(h.id)}?language=${enc(language())}`, { on })).then((done) => {
      if (done && !on) spareLeft(h.key, this.view?.hotkeys);
    });
  }

  /** @param {Hotkey} h */
  async #remove(h) {
    if (!await this.#change(h.id, () => api.del(`/api/hotkeys/${enc(h.id)}?language=${enc(language())}`))) return;
    toast(t(isMouse(h.key) || deviceOf(h.key) ? 'removedButton' : maySpare(h.key) ? 'removedSpare' : 'removed', { key: hotkeyText(h.key, h.sign) }), {
      kind: 'ok',
      action: { label: t('undo'), run: () => this.#change('', () => api.post(`/api/hotkeys?language=${enc(language())}`, { key: h.key, do: h.do, on: h.on })) },
    });
    spareLeft(h.key, this.view?.hotkeys);
  }

  /** Turns on the microphone hold to talk keeps muted, as a press of the microphone's key would. */
  #microphoneOn() {
    this.#change('talk', async () => {
      await api.post('/api/quick', { action: 'microphone_toggle' });
      return api.get(`/api/hotkeys?language=${enc(language())}`);
    });
  }

  /** What a hotkey does, in words. @param {Hotkey} h */
  #name = (h) => actionText(h.do, h.what, h.name);

  /* ─── The drawn keyboard ─── */

  /** The hotkeys on a key of the drawing, by the names it goes by. @param {string[]} names */
  #on(names) {
    return (this.view?.hotkeys ?? []).filter((h) => names.includes(bareKey(h.key)));
  }

  /** A line of a key's or a button's menu: one of its hotkeys. @param {Hotkey} h @returns {import('../../kit/menu.js').MenuItem} */
  #line = (h) => ({ label: this.#name(h), detail: hotkeyText(h.key, h.sign), icon: actionIcon(h.do.action), run: () => this.#edit(h) });

  /** What the drawn keys do. @param {Boards} boards @param {import('../../lib/board.js').Board} board */
  #marks(boards, board) {
    /** @type {Record<string, import('../../kit/keymap.js').Mark>} */
    const marks = {};
    for (const key of board.keys) {
      const knob = knobKeys(key);
      const here = this.#on(knob.length ? knob.map(([name]) => name) : [boards.keys[key.code]?.key ?? '', key.own ?? ''].filter(Boolean));
      if (!here.length && !knob.length) continue;
      const line = this.#line;
      /** @type {import('../../kit/menu.js').MenuItem[]} */
      const add = knob.length
        ? knob.map(([name, how]) => ({ label: t(how), icon: 'plus', run: () => this.#edit(null, key.own ? { key: name } : { with: name }) }))
        : [{ label: t('newWith', { key: key.name }), icon: 'plus', run: () => this.#new(key) }];
      if (key.turns && !here.length && KNOB_ACTIONS.every((id) => this.offered.some((o) => o.id === id))) {
        add.unshift({ label: t('knobVolume'), detail: t('knobVolumeText'), icon: 'volume', run: () => this.#knobVolume(knob.map(([name]) => name)) });
      }
      marks[key.id] = {
        text: here.map((h) => `${hotkeyText(h.key, h.sign)}: ${this.#name(h)}`).join('\n'),
        tone: here.length ? '' : 'plain',
        icon: here.length ? actionIcon(here[0].do.action) : '',
        count: here.length,
        items: onThisPc() ? [...here.map(line), ...(here.length ? [/** @type {const} */ ({ separator: true })] : []), ...add] : undefined,
      };
    }
    return marks;
  }

  /** Gives a knob the volume: turned right, turned left, pressed. @param {string[]} keys */
  #knobVolume(keys) {
    this.#change('', async () => {
      let view = this.view;
      for (const [i, action] of KNOB_ACTIONS.entries()) {
        view = await api.post(`/api/hotkeys?language=${enc(language())}`, { key: keys[i], do: { action } });
      }
      return /** @type {Hotkeys} */ (view);
    });
  }

  /** A new hotkey with a key of the drawing. @param {BoardKey} key */
  #new(key) {
    const known = this.boards?.keys[key.code];
    // One that only the keyboard tells of stands alone: nothing else uses it.
    if (key.own && !known) { this.#edit(null, { key: key.own }); return; }
    // Whether Windows sees one, and what it sends, shows when it is pressed.
    if (key.own || !known) { this.#edit(null, { extra: key.name, sends: !!key.own }); return; }
    // Keys nothing else uses stand alone.
    const alone = /^(F(1[3-9]|2[0-4])|Pause|ScrollLock|Launch\w+)$/.test(known.key);
    this.#edit(null, alone ? { key: known.key } : { with: known.key });
  }

  /**
   * The keyboard, and the mouse beside it while the keyboard's keys can be big enough
   * (pages/keyboard.css); or another device, where there is one and it is chosen.
   */
  #boards() {
    const boards = this.boards;
    if (!boards) return nothing;
    const device = chosenDevice(boards);
    const board = drawnBoard(boards);
    return html`${devicePicker(boards, () => this.requestUpdate())}${device ? this.#device(boards, device)
      : html`<div class="kb-boards" .style=${`--kb-cols: ${board.w}`}>${this.#keyboard(boards, board)}${this.#mouse(boards)}</div>`}`;
  }

  /** A stick, a gamepad, pedals or a Stream Deck. @param {Boards} boards @param {Controller} device */
  #device(boards, device) {
    const board = buttonBoard(device, Math.min(SIDE_BY_SIDE, Math.max(6, Math.floor(window.innerWidth / 60))));
    const help = !onThisPc() ? t('mouseLook') : device.kind === 'deck' ? t('deviceDeckText') : t('deviceText');
    return html`<cd-section heading=${t('buttons')} help=${help}>
      <cd-keymap label=${device.name} .board=${board} .marks=${this.#marks(boards, board)} .down=${this.down} ?disabled=${!onThisPc()}
        @key=${(/** @type {CustomEvent} */ e) => this.#new(/** @type {BoardKey} */ (board.keys.find((k) => k.id === e.detail.id)))}></cd-keymap>
    </cd-section>`;
  }

  /** @param {Boards} boards @param {import('../../lib/board.js').Board} board */
  #keyboard(boards, board) {
    // One that keeps its keys itself can give any of them to a hotkey.
    const keeps = boards.keyboards.find((k) => k.keeps_keys);
    const help = !onThisPc() ? t('yoursLook') : keeps ? `${t('yoursText')} ${t('yoursKeys', { name: keeps.name })}` : t('yoursText');
    const known = (/** @type {BoardKey} */ k) => !!boards.keys[k.code] || !k.code;
    return html`<cd-section class="kb-keyboard" heading=${t('yours')} help=${help} .actions=${boardPicker(boards, () => this.requestUpdate())}>
      <cd-keymap label=${t('yours')} .board=${board} .marks=${this.#marks(boards, board)} .pickable=${known} ?disabled=${!onThisPc()}
        @key=${(/** @type {CustomEvent} */ e) => this.#new(/** @type {BoardKey} */ (board.keys.find((k) => k.id === e.detail.id)))}></cd-keymap>
    </cd-section>`;
  }

  /* ─── The drawn mouse ─── */

  /** What the drawn mouse's buttons do: those with a hotkey open a menu; the others make one at once. */
  #mouseMarks() {
    /** @type {Record<string, import('../../kit/mousemap.js').MouseMark>} */
    const marks = {};
    for (const id of MOUSE_PICKABLE) {
      const here = this.#on([id]);
      if (!here.length) continue;
      marks[id] = {
        text: here.map((h) => `${hotkeyText(h.key, h.sign)}: ${this.#name(h)}`).join('\n'),
        icon: actionIcon(here[0].do.action),
        count: here.length,
        items: onThisPc() ? [...here.map(this.#line), { separator: true },
          { label: t('newWith', { key: keyWord(id) }), icon: 'plus', run: () => this.#edit(null, { key: id }) }] : undefined,
      };
    }
    return marks;
  }

  /**
   * The mouse: any mouse's buttons work, so it is always drawn, with the way to its own
   * settings where Candela knows it. Its name is long and the drawing narrow, so only the
   * tooltip says it; where Candela knows several, the choice does.
   * @param {Boards} boards
   */
  #mouse(boards) {
    const mouse = chosenMouse(boards);
    const name = mouse?.name || t('mouse');
    const settings = mouse?.settings ? html`<cd-button small ghost icon-only icon="settings" label=${t('mouseSettingsOf', { name })}
      href=${`#/devices/${enc(mouse.id)}/mouse`}></cd-button>` : nothing;
    const picker = mousePicker(boards, () => this.requestUpdate());
    return html`<cd-section class="kb-mouse" heading=${t('mouse')} help=${onThisPc() ? t('mouseText') : t('mouseLook')}
      .actions=${picker === nothing && settings === nothing ? null : html`${picker}${settings}`}>
      <cd-mousemap label=${name} .marks=${this.#mouseMarks()} ?disabled=${!onThisPc()}
        @button=${(/** @type {CustomEvent} */ e) => this.#edit(null, { key: e.detail.id })}></cd-mousemap>
    </cd-section>`;
  }

  /* ─── The list ─── */

  /** What is wrong with a hotkey; '' when it works. @param {{ state: string | null }} h */
  #trouble({ state }) {
    return {
      off: t('off'), gone: t('gone'), same_key: t('sameKey'), unreadable: t('unreadable'), taken: t('taken'), starting: t('starting'),
      no_keyboard: t('noKeyboard'), no_device: t('noDevice'),
    }[/** @type {string} */ (state)] ?? '';
  }

  /** What can no longer be typed. @param {Hotkey} h */
  #noLonger(h) {
    if (!h.on || !h.types.length) return '';
    const types = typesText(h.types);
    return types.language ? t('noLongerIn', types) : t('noLonger', types);
  }

  /** @param {Hotkey} h */
  #row(h) {
    const trouble = this.#trouble(h);
    const last = h.last ? t('lastAt', { time: fmtClock(new Date(h.last.at * 1000)), text: h.last.text }) : '';
    const name = this.#name(h);
    const here = onThisPc();
    return html`<cd-item icon=${actionIcon(h.do.action)} heading=${name} description=${h.device || this.#noLonger(h)} status=${trouble || last}
      tone=${trouble ? (['off', 'starting'].includes(h.state) ? '' : 'warn') : h.last?.ok === false ? 'warn' : ''} ?dim=${!h.on}
      .end=${html`<cd-keys .value=${h.key} .sign=${h.sign}></cd-keys>`} ?open=${here} @open=${() => this.#edit(h)}
      .after=${here ? html`<cd-switch hide-label label=${t('onOff', { name })} .checked=${h.on} ?disabled=${!!this.working}
          @change=${(/** @type {Event} */ e) => this.#turn(h, /** @type {any} */ (e.currentTarget).checked)}></cd-switch>
        <cd-menu placement="bottom-end" .items=${[
          { label: t('edit'), icon: 'edit', run: () => this.#edit(h) },
          { separator: true },
          { label: t('remove'), icon: 'trash', danger: true, run: () => this.#remove(h) },
        ]}><cd-button icon-only ghost small icon="more" label=${t('more', { key: hotkeyText(h.key, h.sign) })}></cd-button></cd-menu>` : null}></cd-item>`;
  }

  /** The on-screen display's key, set on its own page. @param {Hotkeys['display']} display */
  #display(display) {
    if (!display?.key) return nothing;
    const trouble = this.#trouble(display);
    return html`<cd-item icon="osd" heading=${actionText({ action: 'display_toggle' })} status=${trouble} tone=${trouble && display.state !== 'off' ? 'warn' : ''}
      ?dim=${!display.on} .end=${html`<cd-keys .value=${display.key} .sign=${display.sign}></cd-keys>`} href="#/osd"></cd-item>`;
  }

  /** @param {Hotkeys} view */
  #list(view) {
    const any = view.hotkeys.length > 0;
    const starters = STARTERS.filter((a) => this.offered.some((o) => o.id === a.action));
    return html`<cd-section heading=${t('hotkeys')} help=${t('hotkeysText')} .actions=${onThisPc()
      ? html`<cd-button primary icon="plus" label=${t('add')} ?disabled=${!this.offered.length} @click=${() => this.#edit(null)}></cd-button>` : null}>
      ${any ? nothing : html`<cd-empty heading=${t('none')} text=${onThisPc() ? t('noneText') : ''} .actions=${onThisPc() ? starters.map((a) => html`<cd-button
          icon=${actionIcon(a.action)} label=${actionText(a)} @click=${() => this.#edit(null, { action: a })}></cd-button>`) : null}></cd-empty>`}
      ${view.talk_muted ? html`<cd-note tone="warn" live text=${t('talkMuted')}>${onThisPc() ? html`<cd-button small label=${t('talkOn')} ?disabled=${!!this.working}
        @click=${() => this.#microphoneOn()}></cd-button>` : nothing}</cd-note>` : nothing}
      ${any || view.display?.key ? html`<cd-list label=${t('hotkeys')}>${repeat(view.hotkeys, (h) => h.id, (h) => this.#row(h))}${this.#display(view.display)}</cd-list>` : nothing}
      ${this.#decks()}
    </cd-section>`;
  }

  /** The Stream Decks Candela lists: their keys are the Stream Deck app's to give, with Candela's plugin. */
  #decks() {
    const decks = this.boards?.stream_decks ?? [];
    if (!Array.isArray(decks) || !decks.length) return nothing;
    return html`<cd-list class="kb-decks" label=${t('deck')}><cd-item icon="link" heading=${formatList(decks.map((d) => d.name))} description=${t('deckText')}
      href="#/settings/connections/stream-deck"></cd-item></cd-list>`;
  }

  /** @param {Hotkeys} view */
  #onScreen(view) {
    return html`<cd-section heading=${t('onScreen')} help=${t('noteText')}>
      <cd-list label=${t('onScreen')}><cd-item icon="osd" heading=${t('note')}
        .after=${html`<cd-switch hide-label label=${t('note')} .checked=${view.note} ?disabled=${!onThisPc()}
          @change=${(/** @type {Event} */ e) => this.#change('note', () => api.patch(`/api/hotkeys?language=${enc(language())}`, { note: /** @type {any} */ (e.currentTarget).checked }))}></cd-switch>`}></cd-item></cd-list>
    </cd-section>`;
  }

  /* ─── Without Windows' hotkeys ─── */

  /** @param {string} command */
  async #copy(command) {
    if (await copyText(command)) toast(t('copied'), { kind: 'ok', timeout: 2000 });
    else toast(t('copyFailed'), { kind: 'warn' });
  }

  #commands() {
    const groups = [...new Set(this.offered.map((o) => o.group))];
    const row = (/** @type {string} */ id, /** @type {string} */ name, /** @type {string} */ command) => html`<cd-item icon=${actionIcon(id)} heading=${name}
      .description=${html`<code>${command}</code>`} .after=${html`<cd-button small icon="copy" label=${t('copy')} full-label=${t('copyNamed', { command })}
        @click=${() => this.#copy(command)}></cd-button>`}></cd-item>`;
    const rows = (/** @type {Offered} */ o) => (o.choices ? o.choices.map((c) => row(o.id, choiceAction(o, c), commandOf(o, c)))
      : [row(o.id, offeredName(o), commandOf(o))]);
    return html`<cd-section heading=${t('commands')} help=${t('commandsText')}>${groups.map((g) => html`<cd-section level="3" heading=${groupName(g)}>
      <cd-list label=${groupName(g)}>${this.offered.filter((o) => o.group === g && !o.key_only).flatMap(rows)}</cd-list></cd-section>`)}</cd-section>`;
  }

  render() {
    const [e, view] = [this.error, this.view];
    if (e) return e.missing ? html`<cd-note text=${t('older')}></cd-note>` : html`<cd-note tone="bad" heading=${t('couldnt')} text=${e.message}></cd-note>`;
    if (!view) return html`<cd-toolbar text=${t('loading')}></cd-toolbar>`;
    if (!Array.isArray(view.hotkeys)) return html`<cd-note text=${t('older')}></cd-note>`;
    if (!view.supported) return this.#commands();
    return html`${onThisPc() ? nothing : html`<cd-note text=${t('otherPc')}></cd-note>`}
      ${this.#boards()}${this.#list(view)}${this.#onScreen(view)}`;
  }
}
customElements.define('cd-keyboard-hotkeys', CdKeyboardHotkeys);
