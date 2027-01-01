// @ts-check
// The dialog that makes a hotkey or changes one: what it does, and with which profile,
// look or sound; then its key, pressed on the keyboard. The service says which key that
// was and what it costs: AltGr no longer types a sign, another program had it, or it is
// already for something else (crates/candela-daemon/src/hotkeys.rs; docs/develop/api/quick-control.md,
// "Hotkeys").

import { api, reportError, toast } from '../../core.js';
import { html, nothing } from '../../base/lit.js';
import { openDialog } from '../../kit/dialog.js';
import '../../kit/button.js';
import '../../kit/display.js';
import '../../kit/form-row.js';
import '../../kit/hotkey.js';
import '../../kit/layout.js';
import '../../kit/select.js';
import '../../kit/slider.js';
import { actionText, choiceName, choiceText, chosen, groupName, offeredName, pressSign } from '../../lib/actions.js';
import { MODIFIER_NAMES, deviceOf, hotkeyParts, hotkeyService, hotkeyText, isMouse, isTurn, sameHotkey } from '../../lib/hotkey.js';
import { formatList, language, messages } from '../../lib/i18n.js';
import { languageName } from '../../lib/keyboard.js';
import { SPARE } from '../../lib/stored.js';
import { enc } from '../../lib/util.js';
import { spareLeft } from './spare-left.js';

/** @typedef {import('../../lib/actions.js').Action} Action @typedef {import('../../lib/actions.js').Offered} Offered */
/** @typedef {import('../../lib/hotkey.js').Checked} Checked */
/**
 * A hotkey as `GET /api/hotkeys` has it. `types`: what AltGr types with its key on the
 * user's keyboards; `last`: what it did last (`at` in seconds since 1970).
 * `device`: what the device of a numbered button is called.
 * @typedef {{ id: string, key: string, sign: string | null, device?: string | null, do: Action, name: string, what: string | null, on: boolean, state: string,
 *   types: { text: string, language: string }[], last: { at: number, ok: boolean, text: string } | null }} Hotkey
 * `talk_muted`: hold to talk keeps the microphone muted, and no key for it is connected.
 * `admin`: whether the service has administrator rights (Windows; null elsewhere).
 * @typedef {{ supported: boolean, note: boolean, talk_muted?: boolean, admin?: boolean | null, hotkeys: Hotkey[], display: { key: string, sign: string | null, on: boolean, state: string | null } }} Hotkeys
 */
/**
 * What a new hotkey starts with: what it does; a `key` ("Ctrl+Alt+L"), or `with`, one
 * that needs modifiers ("L"); `extra`, the name of a key that has to be pressed to know
 * which it is, and may send nothing yet; `sends`: that one does. `on`: the key is one of
 * a keyboard that keeps its keys itself; `store` has it send the hotkey's key, and says
 * whether it does.
 * @typedef {{ action?: Action, key?: string, with?: string, extra?: string, sends?: boolean, on?: { heading: string, store: ((key: string) => Promise<boolean>) | null } }} Start
 */

const t = messages('keyboard.hotkey', {
  title: 'New hotkey',
  change: 'Change the hotkey',
  does: 'What it does',
  choose: 'Choose…',
  key: 'Key',
  keyHelp: 'Click, then press the keys together, or a button of your mouse, a stick, a gamepad or a Stream Deck.',
  // There is nothing to choose.
  'none.look': 'There are no looks yet. Save one on the Lighting page.',
  'none.gpu_preset': 'There are no presets yet. Make one on the Performance page.',
  'none.mixer_mute': 'There are no sounds yet. Add one on the Audio page.',
  nothing: 'There is nothing to choose yet.',
  // What goes with an action.
  talk: 'Your microphone is on while you hold the key, and muted while you don’t. That starts when you first press it: until then, nothing is muted.',
  talkAdmin: 'Candela runs without administrator rights: over a window that has them, Windows hides the key while you hold it, so a press there turns the microphone on and the next one mutes it.',
  held: 'Hold the key and it goes on.',
  presses: 'The key it presses stays down for as long as you hold yours.',
  // What a key costs.
  usedBy: '{key} is the key for “{by}” now. If you save, that hotkey is removed.',
  usedByDisplay: '{key} shows and hides the on-screen display now. If you save, the display no longer has a key.',
  types: 'AltGr types {signs} with this key. While the hotkey is on, it no longer does.',
  typesIn: 'AltGr types {signs} with this key on your {language} keyboard. While the hotkey is on, it no longer does.',
  common: 'Many programs use {key} themselves. While the hotkey is on, it no longer reaches them.',
  numLock: 'Only with Num Lock on: with it off, this key is {twin}, the key for “{name}”.',
  taken: 'Another program has {key} at the moment. Candela tries again every minute, until it is free.',
  shared: 'The program in front gets the click too.',
  seen: 'Games go on seeing this button too.',
  inGame: '{key} in {game}: {actions}',
  inGameMore: { one: '{key} in {game}: {actions} and one more', other: '{key} in {game}: {actions} and {n} more' },
  extra: '{name} does nothing in Windows until its maker’s program gives it a key, for example F13 to F24, which no other program uses. After that, press it here.',
  press: 'Press {name} on your keyboard now.',
  unheard: 'Only the keyboard itself tells Candela of this key, while Candela lights it. No keyboard with this key is there now.',
  away: 'The device with this button isn’t plugged in now, or Candela can’t read its buttons.',
  turn: 'A turn of the knob can’t be held. Choose another key for this.',
  // "Press a key" on a key with Ctrl, Alt, Shift or Win: the keyboard types the key itself while it is held.
  bare: '“{action}” works only on a key without Ctrl, Alt, Shift or Win.',
  kept: 'This hotkey keeps working, but while you hold it the keyboard may type its key too.',
  // A key the keyboard keeps itself.
  stored: 'The keyboard keeps {key} on this key for it. Without Candela the key does nothing.',
  noneSpare: 'Every spare key from F13 to F24 is in use.',
  cancel: 'Cancel',
  save: 'Save',
  saving: 'Saving…',
  remove: 'Remove',
  unsavedNew: 'the new hotkey',
  unsavedChange: 'the changes to the hotkey',
  set: '{key}: {what}',
});

/** Modifiers to go with a key, the first ones free first; Ctrl+Shift is what programs use most. */
const WITH = ['Ctrl+Alt', 'Ctrl+Alt+Shift', 'Ctrl+Shift', 'Alt+Shift'];

/** As many of a game's actions on a key are named; the rest are counted. */
const IN_GAME = 3;

/** Whether a key can be taken without anyone missing it. @param {Checked} c */
const isFree = (c) => !c.problem && !c.used_by && !c.types?.length && !c.common && !c.taken && !c.games?.length;

/**
 * What the service says of `key`; null when it doesn't answer.
 * @param {string} key @param {string} [except]
 */
const check = (key, except) => hotkeyService.check(except ? { key, except } : { key }).catch(() => null);

/** The first free key with `key` in it; without one, the first that can be a hotkey. @param {string} key */
async function freeKey(key) {
  /** @type {Checked | null} */
  let usable = null;
  for (const held of WITH) {
    const found = await check(`${held}+${key}`);
    if (!found) return usable;
    if (isFree(found)) return found;
    if (!found.problem && !found.used_by) usable ??= found;
  }
  return usable;
}

/** Modifiers to go with F13 to F24, which stand alone as long as there are any. Not Win: Windows uses those itself. */
const WITH_SPARE = ['', 'Ctrl+', 'Shift+', 'Alt+', 'Ctrl+Shift+', 'Ctrl+Alt+', 'Alt+Shift+', 'Ctrl+Alt+Shift+'];

/** The first of F13 to F24 that is free; '' without one. @param {string[]} used */
async function spareKey(used) {
  for (const key of WITH_SPARE.flatMap((held) => SPARE.map((name) => held + name))) {
    if (used.some((k) => sameHotkey(k, key))) continue;
    const found = await check(key);
    if (!found) return key;
    if (isFree(found)) return key;
  }
  return '';
}

/** What AltGr types with a key, in words. @param {{ text: string, language: string }[]} types */
export function typesText(types) {
  const signs = formatList([...new Set(types.map((x) => x.text))]);
  // "German", whichever country's: that is how people tell their keyboards apart.
  return { signs, language: types.length === 1 ? languageName(types[0].language.split('-')[0], language()) : '' };
}

/**
 * @param {{ view: Hotkeys, offered: Offered[], hotkey?: Hotkey | null, start?: Start, onView: (view: Hotkeys, saved?: { key: string, action: Action }) => void,
 *   onClose?: () => void }} what
 *   `hotkey`: the one to change. `onView` gets the list after a change; `saved` is what was.
 */
export function editHotkey({ view, offered, hotkey = null, start = {}, onView, onClose }) {
  /** @type {{ key: string, sign: string | null, action: Action | null }} */
  const draft = { key: hotkey?.key ?? start.key ?? '', sign: hotkey?.sign ?? null, action: hotkey?.do ?? start.action ?? null };
  /** What stands on the key it presses, where its name doesn't say. @type {string | null} */
  let onPressed = hotkey?.do.action === 'key_press' ? pressSign(hotkey.do, hotkey.what) : null;
  /** What the service says of the key. @type {Checked | null} */
  let found = null;
  let error = '';
  let working = false;
  /** What it does is said, so the key comes next: the field records at once. */
  const press = !draft.key && !start.with && !!(draft.action || start.extra);
  const asked = JSON.stringify(draft);
  /** The key it starts with is only a suggestion: closing it then loses nothing. */
  let touched = false;
  const now = () => offered.find((o) => o.id === draft.action?.action);

  /** Another thing to do, with the first choice no hotkey has yet. @param {string} id */
  function choose(id) {
    const to = offered.find((o) => o.id === id);
    if (!to) return;
    if (to.id === hotkey?.do.action) draft.action = hotkey.do;
    else if (to.number) draft.action = { action: id, [to.number.field]: (to.number.min + to.number.max) / 2 };
    else {
      const has = (/** @type {number} */ i) => view.hotkeys.some((h) => h.do.action === id && chosen(to, h.do) === i);
      const free = (to.choices ?? []).findIndex((_, i) => !has(i));
      draft.action = { action: id, ...(to.choices?.[Math.max(free, 0)]?.set ?? {}) };
    }
    set();
  }

  function set() {
    touched = true;
    error = '';
    dlg.requestUpdate();
  }

  /** The key's modifiers and what it costs, once the service says so. @param {Checked | null} said */
  function take(said) {
    found = said;
    if (said?.key && !said.problem) Object.assign(draft, { key: said.key, sign: said.sign ?? null });
    dlg.requestUpdate();
  }

  /** What goes with the action: a list to choose from, or how much. */
  const more = () => {
    const to = now();
    if (!to || !draft.action) return nothing;
    if (to.id === 'key_press') {
      return html`<cd-hotkey layout="row" label=${choiceName(to.id)} press modifiers required .value=${String(draft.action.keys ?? '')} .sign=${onPressed} ?disabled=${working}
        @change=${(/** @type {Event} */ e) => {
          const { value, sign } = /** @type {import('../../kit/hotkey.js').CdHotkey} */ (e.currentTarget);
          onPressed = sign;
          draft.action = { action: to.id, keys: value };
          set();
        }}></cd-hotkey>`;
    }
    if (to.number) {
      const { field, min, max, step } = to.number;
      return html`<cd-slider layout="row" percent label=${choiceName(to.id)} min=${min} max=${max} step=${step} .value=${Number(draft.action[field])} ?disabled=${working}
        @input=${(/** @type {Event} */ e) => { draft.action = { action: to.id, [field]: /** @type {any} */ (e.currentTarget).value }; set(); }}></cd-slider>`;
    }
    if (!to.choices) return nothing;
    if (!to.choices.length) {
      const none = t(/** @type {any} */ (`none.${to.id}`));
      return html`<cd-form-row .content=${html`<cd-note text=${none === `none.${to.id}` ? t('nothing') : none}></cd-note>`}></cd-form-row>`;
    }
    const at = chosen(to, draft.action);
    // What it was for is gone: the list says so, and saves nothing until another is chosen.
    const gone = at < 0 && hotkey ? [{ value: '-1', label: actionText(hotkey.do, hotkey.what, hotkey.name), disabled: true }] : [];
    return html`<cd-select layout="row" label=${choiceName(to.id)} .value=${String(at)} ?disabled=${working}
      .options=${[...gone, .../** @type {import('../../lib/actions.js').Choice[]} */ (to.choices).map((c, i) => ({ value: String(i), label: choiceText(to, c) }))]}
      @change=${(/** @type {Event} */ e) => {
        draft.action = { action: to.id, ...to.choices?.[Number(/** @type {any} */ (e.currentTarget).value)]?.set };
        set();
      }}></cd-select>`;
  };

  /** What to know about the action chosen. */
  const about = () => {
    const to = now();
    if (to?.id === 'microphone_talk') return view.admin === false ? `${t('talk')} ${t('talkAdmin')}` : t('talk');
    if (to?.id === 'key_press') return t('presses');
    return to?.repeats ? t('held') : '';
  };

  /** Whether another hotkey loses its key to this one. */
  const takes = () => !!found?.used_by && hotkey?.on !== false;

  /**
   * Whether "Press a key" is on a keyboard's key with modifiers. Candela lets go of them
   * for the key it presses, and then the keyboard's own repeats reach the program in front.
   */
  const pressesWithModifiers = () => draft.action?.action === 'key_press' && !!draft.key && !deviceOf(draft.key) && !isMouse(draft.key)
    && found?.heard == null && hotkeyParts(draft.key).some((p) => MODIFIER_NAMES.includes(/** @type {any} */ (p)));

  /** Such a one that exists already goes on working. */
  const kept = () => hotkey?.do.action === 'key_press' && sameHotkey(hotkey.key, draft.key);

  /** Whether the key can't do what is chosen: a turn of a knob isn't held, and "Press a key" wants a key alone. */
  const cannot = () => (draft.action?.action === 'microphone_talk' && isTurn(draft.key)) || (pressesWithModifiers() && !kept());

  /** What the key costs, one note for each. */
  const costs = () => {
    if (!draft.key) return start.extra ? html`<cd-note text=${t(start.sends ? 'press' : 'extra', { name: start.extra })}></cd-note>` : nothing;
    const key = hotkeyText(draft.key, draft.sign);
    const by = takes() ? found?.used_by : null;
    const types = found?.types?.length ? typesText(found.types) : null;
    const still = hotkey?.state === 'taken' && sameHotkey(hotkey.key, draft.key);
    // A button of the mouse or of a stick costs one thing only: the program in front has it as well.
    const paid = found?.shared ? html`<cd-note live text=${t(deviceOf(draft.key) ? 'seen' : 'shared')}></cd-note>` : html`
      ${found?.taken || still ? html`<cd-note tone="warn" live text=${t('taken', { key })}></cd-note>` : nothing}
      ${types ? html`<cd-note live text=${types.language ? t('typesIn', types) : t('types', types)}></cd-note>` : nothing}
      ${found?.common ? html`<cd-note live text=${t('common', { key })}></cd-note>` : nothing}
      ${found?.num_lock ? html`<cd-note live data-role="hk-num-lock" text=${t('numLock', { twin: hotkeyText(found.num_lock.key, null), name: found.num_lock.name })}></cd-note>` : nothing}`;
    // What the key does in a game whose keys were read (Keybinds › Games): the first few, and how many more.
    const games = (found?.games ?? []).map((g) => {
      const first = g.actions.slice(0, IN_GAME);
      const more = g.actions.length - first.length + (g.more ?? 0);
      const said = { key, game: g.name, actions: formatList(first, 'unit') };
      return html`<cd-note live text=${more > 0 ? t('inGameMore', { ...said, n: more }) : t('inGame', said)}></cd-note>`;
    });
    const to = now();
    const alone = pressesWithModifiers() ? html`<cd-note tone="warn" live text=${kept() ? t('kept') : t('bare', { action: to ? offeredName(to) : '' })}></cd-note>` : nothing;
    return html`
      ${cannot() && !pressesWithModifiers() ? html`<cd-note tone="warn" live text=${t('turn')}></cd-note>` : nothing}
      ${alone}
      ${found?.heard === false ? html`<cd-note tone="warn" live text=${t(deviceOf(draft.key) ? 'away' : 'unheard')}></cd-note>` : nothing}
      ${by ? html`<cd-note tone="warn" live text=${by.id === 'osd' ? t('usedByDisplay', { key }) : t('usedBy', { key, by: actionText(by.do, by.what, by.name) })}></cd-note>` : nothing}
      ${paid}
      ${games}`;
  };

  const actions = () => [
    ...(draft.action ? [] : [{ value: '', label: t('choose'), disabled: true }]),
    // An action whose module is gone isn't offered, but it is what this hotkey does.
    ...(hotkey && !offered.some((o) => o.id === hotkey.do.action) ? [{ value: hotkey.do.action, label: actionText(hotkey.do, hotkey.what, hotkey.name) }] : []),
    ...offered.map((o) => ({ value: o.id, label: offeredName(o), group: groupName(o.group) })),
  ];

  const body = () => html`<cd-stack gap="l">
    <cd-form>
      <cd-select layout="row" ?autofocus=${!press} label=${t('does')} help=${about()} settle="-1" .options=${actions()} .value=${draft.action?.action ?? ''} ?disabled=${working}
        @change=${(/** @type {Event} */ e) => choose(/** @type {any} */ (e.currentTarget).value)}></cd-select>
      ${more()}
      ${start.on ? nothing : html`<cd-hotkey layout="row" label=${t('key')} help=${t('keyHelp')} modifiers takeover required mouse .value=${draft.key} .sign=${draft.sign} status=${deviceOf(draft.key) ? found?.device ?? hotkey?.device ?? '' : ''} except=${hotkey?.id ?? nothing}
        ?autofocus=${press} ?disabled=${working} @change=${(/** @type {Event} */ e) => { touched = true; error = ''; take(/** @type {import('../../kit/hotkey.js').CdHotkey} */ (e.currentTarget).found); }}></cd-hotkey>`}
    </cd-form>
    ${start.on ? html`<cd-note text=${t('stored', { key: hotkeyText(draft.key, draft.sign) })}></cd-note>` : costs()}
    ${error ? html`<cd-note tone="bad" live text=${error}></cd-note>` : nothing}
  </cd-stack>`;

  /** Whether everything is chosen. */
  const whole = () => {
    const to = now();
    return !!draft.key && !!draft.action && !cannot() && (!to?.choices || chosen(to, draft.action) >= 0)
      && (to?.id !== 'key_press' || !!draft.action.keys);
  };

  const footer = () => html`${hotkey ? html`<cd-button class="left" ghost icon="trash" label=${t('remove')} ?disabled=${working} @click=${() => remove()}></cd-button>` : nothing}
    <cd-button label=${t('cancel')} ?disabled=${working} @click=${() => dlg.tryClose()}></cd-button>
    <cd-button primary label=${t('save')} busy-label=${t('saving')} ?busy=${working} ?disabled=${!whole()} @click=${() => save()}></cd-button>`;

  const dlg = openDialog({
    heading: start.on?.heading ?? (hotkey ? t('change') : t('title')),
    size: 'm',
    body,
    footer,
    onClose,
    unsaved: () => (touched && !working && JSON.stringify(draft) !== asked ? (hotkey ? t('unsavedChange') : t('unsavedNew')) : null),
  });

  // As soon as the dialog is open and gives it the focus.
  if (press) dlg.addEventListener('focusin', () => /** @type {import('../../kit/hotkey.js').CdHotkey | null} */ (dlg.querySelector('cd-hotkey[autofocus]'))?.record(), { once: true });
  // What the user pressed meanwhile counts more than an answer about the key it starts with.
  const first = start.with ? freeKey(start.with) : draft.key ? check(draft.key, hotkey?.id) : null;
  first?.then((said) => { if (dlg.open && (start.with ? !draft.key : sameHotkey(said?.key ?? '', draft.key))) take(said); });

  /**
   * @param {() => Promise<Hotkeys | null>} change  Null: the user thought better of it. @param {{ key: string, action: Action }} [saved]
   *   `saved` without a key: the hotkey is removed.
   */
  async function run(change, saved) {
    working = true;
    error = '';
    dlg.requestUpdate();
    try {
      const after = await change();
      if (!after) return;
      onView(after, saved);
      touched = false;
      dlg.close();
      // Its old key may be one a keyboard still sends for it; told once the keyboard answers.
      if (hotkey && !sameHotkey(hotkey.key, saved?.key ?? '')) spareLeft(hotkey.key, after.hotkeys);
    } catch (e) {
      error = /** @type {any} */ (e)?.message || String(e);
    } finally {
      working = false;
      dlg.requestUpdate();
    }
  }

  const words = `?language=${enc(language())}`;

  function save() {
    const { key, action } = draft;
    if (!action) return;
    const out = { key, do: action, replace: takes() };
    run(async () => {
      // First the keyboard, which may refuse: a hotkey no key has is of no use.
      if (start.on?.store && !await start.on.store(key)) return null;
      return hotkey ? api.patch(`/api/hotkeys/${enc(hotkey.id)}${words}`, out) : api.post(`/api/hotkeys${words}`, out);
    }, { key, action });
  }

  function remove() {
    if (hotkey) run(() => api.del(`/api/hotkeys/${enc(hotkey.id)}${words}`));
  }
}

/** Whether a hotkey does what `action` says. @param {Action} action */
export const does = (action) => (/** @type {Hotkey} */ h) => Object.entries(action).every(([k, v]) => h.do[k] === v);

/** Every hotkey, for a page that shows its own; null where there can be none (Linux, an older service). @returns {Promise<Hotkey[] | null>} */
export async function allHotkeys() {
  const view = await api.get('/api/hotkeys').catch(() => null);
  return view?.supported && Array.isArray(view.hotkeys) ? view.hotkeys : null;
}

/** What the dialog needs. @returns {Promise<[Hotkeys, Offered[]]>} */
const forDialog = async () => {
  const [view, { actions }] = await Promise.all([api.get(`/api/hotkeys?language=${enc(language())}`), api.get('/api/quick/actions')]);
  return [view, actions];
};

/**
 * Makes a key that a keyboard keeps itself a hotkey: the keyboard gets a spare key for
 * it, F13 to F24, which the hotkey then has. `key`: the spare key it sends already;
 * `used`: those that others send.
 * @param {{ heading: string, key: string, used: string[], store: (key: string) => Promise<boolean>, onView: (hotkeys: Hotkey[]) => void }} what
 */
export async function hotkeyOnKey({ heading, key, used, store, onView }) {
  try {
    const [view, offered] = await forDialog();
    const hotkey = key ? view.hotkeys.find((h) => sameHotkey(h.key, key)) ?? null : null;
    const spare = key || await spareKey([...used, ...view.hotkeys.map((h) => h.key)]);
    if (!spare) throw new Error(t('noneSpare'));
    editHotkey({ view, offered, hotkey, start: hotkey ? {} : { key: spare, on: { heading, store: key ? null : store } }, onView: (after) => onView(after.hotkeys) });
  } catch (e) {
    reportError(e);
  }
}

/**
 * Sets the hotkey for `action` from another page (a profile's): changes the one there
 * is, else makes one. Resolves once the dialog is closed.
 * @param {Action} action
 */
export async function hotkeyFor(action) {
  try {
    const [view, offered] = await forDialog();
    await new Promise((closed) => {
      editHotkey({
        view, offered, hotkey: view.hotkeys.find(does(action)) ?? null, start: { action },
        onView: (after, saved) => {
          const h = saved && after.hotkeys.find((x) => sameHotkey(x.key, saved.key));
          if (h) toast(t('set', { key: hotkeyText(h.key, h.sign), what: actionText(h.do, h.what, h.name) }), { kind: 'ok', timeout: 4000 });
        },
        onClose: () => closed(null),
      });
    });
  } catch (e) {
    reportError(e);
  }
}
