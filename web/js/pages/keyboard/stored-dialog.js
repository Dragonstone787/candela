// @ts-check
// The dialog that gives a key of the keyboard, or one way its knob turns, something else
// to do: a list of what there is, and modifiers to go with a plain key. What has
// consequences the service asks about first; then the same button does it anyway. The
// page's own changes (a swap, one put back) ask with askFirst().

import { html, nothing } from '../../base/lit.js';
import { confirmDialog, openDialog } from '../../kit/dialog.js';
import '../../kit/button.js';
import '../../kit/checkbox.js';
import '../../kit/display.js';
import '../../kit/form-row.js';
import '../../kit/layout.js';
import '../../kit/select.js';
import { MODIFIER_NAMES, keyWord } from '../../lib/hotkey.js';
import { messages } from '../../lib/i18n.js';
import { choices, doing, layerName, numberAt, plainNumber, spotName } from '../../lib/stored.js';

/** @typedef {import('../../lib/stored.js').Stored} Stored @typedef {import('../../lib/stored.js').Spot} Spot */
/** @typedef {import('../../lib/stored.js').Warning} Warning @typedef {import('../../lib/stored.js').Change} Change */

const t = messages('keyboard.storedKey', {
  title: '{key}, on “{layer}”',
  does: 'What it does',
  with: 'Together with',
  stores: 'The keyboard keeps this itself: it works on every computer, also without Candela.',
  free: 'No program uses F13 to F24 by itself. To have such a key do something in Candela, use the key as a hotkey.',
  cancel: 'Cancel',
  save: 'Store it',
  anyway: 'Store it anyway',
  saving: 'Storing…',
  unsaved: 'what the key is to do',
  askHeading: 'Store this in the keyboard?',
  // What to ask first.
  'ask.typing': 'This changes a setting the keyboard keeps. Pressed by accident, typing can seem broken.',
  'ask.rollover': 'Pressed by accident, this changes how the keyboard sends its keys. A few old computers don’t see it then.',
  'ask.stuck': 'With this the keyboard stays on that layer. Make sure a key there leads back.',
  'ask.leaves': 'With this the keyboard leaves its cable for a wireless connection, where Candela doesn’t reach it.',
  'ask.system': 'With this the whole keyboard changes between the Mac’s and Windows’ keys, and stays so.',
  'ask.power': 'Pressed by accident, this switches the computer off or sends it to sleep.',
  'ask.windows': 'Windows uses Win with F13 to F24 itself: such a key opens Narrator or Copilot, for example.',
  'ask.dead': 'There is no layer below this one, so the key will do nothing.',
  'ask.other_system': 'The layer below this one is for the other system, so the key will do what it does there.',
  'ask.no_way': 'After this, no key leads to “{layer}”: what its keys do there can’t be reached any more.',
});

/** The heading of a dialog about a spot. @param {Stored} view @param {Spot} at @param {import('../../lib/board.js').Keys} keys */
export const spotTitle = (view, at, keys) => t('title', { key: spotName(view, at, keys), layer: layerName(view, at.layer) });

/** What a warning asks. @param {Warning} w @param {Stored} view */
const asks = (w, view) => t(/** @type {any} */ (`ask.${w.why}`), { layer: layerName(view, w.layer ?? 0) });

/** The warnings of a refused change; none for another error. @param {any} e @returns {Warning[]} */
const warningsOf = (e) => (e?.status === 409 && Array.isArray(e.data?.warnings) ? e.data.warnings : []);

/**
 * Sends a change with `store`; asks what there is to ask, and sends it again if the user
 * says so. Resolves to whether it is stored.
 * @param {Stored} view @param {(sure: boolean) => Promise<void>} store
 */
export async function askFirst(view, store) {
  try {
    await store(false);
  } catch (e) {
    const questions = warningsOf(e);
    if (!questions.length) throw e;
    const yes = await confirmDialog({ heading: t('askHeading'), message: questions.map((w) => asks(w, view)).join(' '), confirm: t('anyway'), danger: false });
    if (yes) await store(true);
    return yes;
  }
  return true;
}

/**
 * @param {{ view: Stored, at: Spot, keys: import('../../lib/board.js').Keys, store: (changes: Change[], sure: boolean) => Promise<void> }} what
 *   `store` sends the change; it throws the service's error.
 */
export function editKey({ view, at, keys, store }) {
  const now = numberAt(view, at);
  const does = view.numbers[now];
  // A shortcut is its plain key with modifiers.
  const bare = does?.is === 'key' && does.with?.length ? plainNumber(view, does.code) : null;
  const before = { to: bare ?? now, with: bare !== null && does?.is === 'key' ? does.with ?? [] : [] };
  const draft = { to: before.to, with: [...before.with] };
  /** @type {Warning[]} */
  let questions = [];
  let error = '';
  let working = false;

  const heading = spotTitle(view, at, keys);
  const offered = choices(view, at, keys);
  // What it does now stays in the list, though Candela doesn't offer it (a macro).
  const options = offered.some((o) => o.value === String(before.to)) ? offered : [{ value: String(before.to), label: doing(view, before.to, at, keys).text }, ...offered];
  const isPlain = () => view.numbers[draft.to]?.is === 'key';
  const code = () => { const d = view.numbers[draft.to]; return d?.is === 'key' ? d.code : ''; };
  const changed = () => draft.to !== before.to || (isPlain() && draft.with.join() !== before.with.join());

  function set() {
    questions = [];
    error = '';
    dlg.requestUpdate();
  }

  const body = () => html`<cd-stack gap="l">
    <cd-form>
      <cd-select layout="row" autofocus label=${t('does')} help=${t('stores')} settle="-1" .options=${options} .value=${String(draft.to)} ?disabled=${working}
        @change=${(/** @type {Event} */ e) => { draft.to = Number(/** @type {any} */ (e.currentTarget).value); set(); }}></cd-select>
      ${isPlain() ? html`<cd-form-row group label=${t('with')} .content=${html`<cd-toolbar>${MODIFIER_NAMES.map((m) => html`<cd-checkbox label=${keyWord(m)}
        .checked=${draft.with.includes(m)} ?disabled=${working} @change=${() => {
          draft.with = MODIFIER_NAMES.filter((x) => (x === m ? !draft.with.includes(x) : draft.with.includes(x)));
          set();
        }}></cd-checkbox>`)}</cd-toolbar>`}></cd-form-row>` : nothing}
    </cd-form>
    ${/^F(1[3-9]|2[0-4])$/.test(code()) ? html`<cd-note text=${t('free')}></cd-note>` : nothing}
    ${questions.map((w) => html`<cd-note tone="warn" live text=${asks(w, view)}></cd-note>`)}
    ${error ? html`<cd-note tone="bad" live text=${error}></cd-note>` : nothing}
  </cd-stack>`;

  const footer = () => html`<cd-button label=${t('cancel')} ?disabled=${working} @click=${() => dlg.tryClose()}></cd-button>
    <cd-button primary label=${questions.length ? t('anyway') : t('save')} busy-label=${t('saving')} ?busy=${working} ?disabled=${!changed()} @click=${() => save()}></cd-button>`;

  const dlg = openDialog({ heading, size: 'm', body, footer, unsaved: () => (changed() && !working ? t('unsaved') : null) });

  async function save() {
    working = true;
    error = '';
    dlg.requestUpdate();
    try {
      await store([{ at, was: now, to: draft.to, ...(isPlain() && draft.with.length ? { with: draft.with } : {}) }], questions.length > 0);
      Object.assign(before, { to: draft.to, with: [...draft.with] });
      dlg.close();
    } catch (e) {
      questions = warningsOf(e);
      if (!questions.length) error = /** @type {any} */ (e)?.message || String(e);
    } finally {
      working = false;
      dlg.requestUpdate();
    }
  }
}
